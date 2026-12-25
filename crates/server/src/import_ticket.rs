//! Import tickets (docs/specs/api.md §19): an Admin's page asks for one and hands it to the
//! desktop app, which then sends a Workspace file itself, from disk, without ever having the
//! Admin's session. A ticket is good for one `POST /api/workspace/import`, for two hours, and
//! only as long as the Admin and the session it was asked for in are. Kept in memory
//! alone, and there as a hash.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use axum::Json;
use axum::extract::{FromRequestParts, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderName};
use infall_core::MemberId;
use serde_json::{Value, json};

use crate::app::Shared;
use crate::auth::{Admin, ONLY_AN_ADMIN, SignedIn, live_session, new_token, token_hash};
use crate::error::ApiError;
use crate::store::Role;
use crate::transfer::{LOCAL_IMPORT, is_empty};

/// How long a ticket may wait for its request. Long, because a proxy may take in the whole
/// file before it passes on so much as the headers: the request begins here only then.
pub const TICKET_TTL_MS: i64 = 2 * 60 * 60 * 1000;
/// The header that carries a ticket. Not `Authorization`, which a proxy in front of the server
/// may use for itself.
const TICKET_HEADER: HeaderName = HeaderName::from_static("x-infall-import-ticket");

/// A ticket that was given and not used yet. No `Debug`, so that it is never printed.
struct Waiting {
    /// `token_hash` of the ticket.
    hash: String,
    /// The hash of the session it was asked for in, as the store keeps it.
    session: String,
    expires_at: i64,
}

/// The tickets that wait to be used: at most one for each Admin.
#[derive(Default)]
pub struct ImportTickets(Mutex<HashMap<MemberId, Waiting>>);

impl ImportTickets {
    fn waiting(&self) -> MutexGuard<'_, HashMap<MemberId, Waiting>> {
        match self.0.lock() {
            Ok(w) => w,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    /// Makes a ticket for `who`, in place of any earlier one of theirs; it is good until
    /// `expires_at`.
    fn make(&self, who: &SignedIn, now: i64, expires_at: i64) -> Result<String, String> {
        let ticket = new_token()?;
        let mut waiting = self.waiting();
        waiting.retain(|_, w| w.expires_at > now);
        waiting.insert(
            who.id(),
            Waiting {
                hash: token_hash(&ticket),
                session: who.token_hash.clone(),
                expires_at,
            },
        );
        Ok(ticket)
    }

    /// Uses `ticket` up: whose it was, and the hash of their session. `None` when it is
    /// unknown, used or too old. Found and taken out in one step, so of several requests
    /// with the same ticket one gets it.
    fn take(&self, ticket: &str, now: i64) -> Option<(MemberId, String)> {
        let hash = token_hash(ticket);
        let mut waiting = self.waiting();
        let admin = waiting
            .iter()
            .find_map(|(admin, w)| (w.hash == hash).then_some(*admin))?;
        let w = waiting.remove(&admin)?;
        (w.expires_at > now).then_some((admin, w.session))
    }
}

/// `POST /api/workspace/import-ticket`: for whom, and when, the import itself is open.
pub async fn ask(State(st): State<Shared>, Admin(who): Admin) -> Result<Json<Value>, ApiError> {
    crate::local::refuse(&st, LOCAL_IMPORT)?;
    if !is_empty(&st).await? {
        return Err(ApiError::NotEmpty);
    }
    let now = st.clock.now();
    let expires_at = now + TICKET_TTL_MS;
    let ticket = st
        .import_tickets
        .make(&who, now, expires_at)
        .map_err(ApiError::internal)?;
    tracing::info!(admin = %who.id().0, "import ticket made");
    Ok(Json(json!({
        "ticket": ticket,
        "expires_at": expires_at,
        "max_bytes": st.config.max_import_bytes,
    })))
}

/// The ticket a request carries: `None` when it carries none, `Some(Err)` when it does in a
/// way that names no single one (more than one header, an empty one, or no text).
fn carried(headers: &HeaderMap) -> Option<Result<&str, ApiError>> {
    let mut sent = headers.get_all(TICKET_HEADER).iter();
    let ticket = sent.next()?.to_str();
    Some(match ticket {
        Ok(ticket) if !ticket.is_empty() && sent.next().is_none() => Ok(ticket),
        _ => Err(ApiError::NotSignedIn),
    })
}

/// The Admin a Workspace file is brought in for: of the import ticket when the request
/// carries one, else of the session.
///
/// A ticket decides alone. A session beside it is not asked, so a ticket that is used, too
/// old or unknown is refused even then, and never quietly becomes an import by whoever is
/// signed in.
pub struct Importer {
    admin: MemberId,
    /// The hash of their session: the request's own, or the one the ticket was asked for in.
    session: String,
    by_ticket: bool,
}

impl Importer {
    pub fn id(&self) -> MemberId {
        self.admin
    }

    /// Whether they are, now, an Admin with that session live; if not, the answer a request
    /// that begins now would get.
    pub async fn check(&self, st: &Shared) -> Result<(), ApiError> {
        match live_session(st, self.session.clone()).await? {
            Some((who, _)) if who.id() != self.admin => Err(ApiError::NotSignedIn),
            Some((who, _)) if who.member.role == Role::Admin => Ok(()),
            Some(_) if !self.by_ticket => Err(ApiError::Forbidden(ONLY_AN_ADMIN)),
            _ => Err(ApiError::NotSignedIn),
        }
    }
}

impl FromRequestParts<Shared> for Importer {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, st: &Shared) -> Result<Self, ApiError> {
        let Some(ticket) = carried(&parts.headers) else {
            let Admin(who) = Admin::from_request_parts(parts, st).await?;
            return Ok(Importer {
                admin: who.id(),
                session: who.token_hash,
                by_ticket: false,
            });
        };
        // Used from here on, whatever comes of the request.
        let (admin, session) = st
            .import_tickets
            .take(ticket?, st.clock.now())
            .ok_or(ApiError::NotSignedIn)?;
        let importer = Importer {
            admin,
            session,
            by_ticket: true,
        };
        importer.check(st).await?;
        Ok(importer)
    }
}
