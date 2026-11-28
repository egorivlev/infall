//! The model the Member chose for the AI sidebar's Claude Code (desktop.md, "The sidebar's
//! model"). One value for the device, kept in a small file in the app's config directory.
//! No Tauri types.

use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;

/// Said when the page offers a value that cannot be a model name.
pub const BAD_MODEL: &str = "That is not a model name Claude Code can be given.";

/// 1 to 80 characters of `A-Z a-z 0-9 . _ : [ ] -`. The page is remote content, so this is
/// all the app takes from it; it is attached to the command line with `=` as well.
pub fn is_valid(model: &str) -> bool {
    (1..=80).contains(&model.len())
        && model
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '[' | ']' | '-'))
}

/// The choice and the file it lives in.
pub struct ModelSetting {
    path: PathBuf,
}

impl ModelSetting {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// The model chosen, or `None` for Claude Code's own default. A missing, unreadable or
    /// damaged file, or a value that fails [`is_valid`], is the default.
    pub fn get(&self) -> Option<String> {
        let text = fs::read_to_string(&self.path).ok()?;
        let value: serde_json::Value = serde_json::from_str(&text).ok()?;
        let model = value.get("model")?.as_str()?;
        is_valid(model).then(|| model.to_owned())
    }

    /// Keeps `model` (`None`: the default). A value that fails [`is_valid`] is refused and
    /// nothing is written.
    pub fn set(&self, model: Option<&str>) -> Result<(), String> {
        if model.is_some_and(|m| !is_valid(m)) {
            return Err(BAD_MODEL.into());
        }
        self.write(model)
            .map_err(|_| "Infall could not keep the model you chose.".to_owned())
    }

    /// Written to a new file beside it, then put in its place.
    fn write(&self, model: Option<&str>) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let text = serde_json::json!({ "model": model }).to_string();
        let mut temp = self.path.clone().into_os_string();
        temp.push(".new");
        let temp = PathBuf::from(temp);
        let mut file = fs::File::create(&temp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(&temp, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_checked() {
        for good in [
            "opus",
            "claude-opus-4-5",
            "claude-sonnet-4-5.20250929",
            "opus[1m]",
            "a:b_c.d",
        ] {
            assert!(is_valid(good), "{good}");
        }
        for bad in [
            "",
            "a b",
            "--x y",
            "a\nb",
            "a/b",
            "é",
            "a=b",
            "\"x\"",
            &"a".repeat(81),
        ] {
            assert!(!is_valid(bad), "{bad:?}");
        }
        assert!(is_valid(&"a".repeat(80)));
    }

    #[test]
    fn the_choice_is_kept_and_refused_when_bad() {
        let dir = std::env::temp_dir().join(format!("infall-model-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let setting = ModelSetting::new(dir.join("sub").join("claude-model.json"));
        assert_eq!(setting.get(), None);
        setting.set(Some("sonnet")).unwrap();
        assert_eq!(setting.get().as_deref(), Some("sonnet"));
        assert_eq!(setting.set(Some("bad value")), Err(BAD_MODEL.to_owned()));
        assert_eq!(setting.get().as_deref(), Some("sonnet"));
        setting.set(None).unwrap();
        assert_eq!(setting.get(), None);
        fs::write(dir.join("sub").join("claude-model.json"), "not json").unwrap();
        assert_eq!(setting.get(), None);
        fs::write(
            dir.join("sub").join("claude-model.json"),
            r#"{"model":"--evil x"}"#,
        )
        .unwrap();
        assert_eq!(setting.get(), None);
        let _ = fs::remove_dir_all(&dir);
    }
}
