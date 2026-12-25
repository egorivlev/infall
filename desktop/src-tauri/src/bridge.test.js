// What bridge.js does, run by the test `the_script_does_what_the_contract_says` (bridge.rs) in
// Node: `sendMove`, and what it asks the page before the app leaves the Workspace. A page's
// window and an app that answers as told. The script itself is read from the file named on the
// command line. Prints nothing when all is well.
'use strict';
const assert = require('node:assert/strict');
const script = require('node:fs').readFileSync(process.argv[2], 'utf8');

const TICKET = 'q83vEjRWeJq83vEjRWeJq83vEjRWeJq83vEjRWeJq80';

/** A page with the bridge on it, whose app does what `commands` say. */
function page(commands) {
  const calls = [];
  const callbacks = new Map();
  const listeners = [];
  const window = {
    location: { origin: 'https://team.example.org' },
    addEventListener(type, fn) {
      listeners.push([type, fn]);
    },
    __TAURI_INTERNALS__: {
      invoke(command, args) {
        if (!(command in commands)) return Promise.resolve(null);
        calls.push([command, args]);
        return commands[command](args);
      },
      transformCallback(fn) {
        callbacks.set(callbacks.size + 1, fn);
        return callbacks.size;
      },
      unregisterCallback(id) {
        callbacks.delete(id);
      }
    }
  };
  window.top = window;
  new Function('window', script)(window);
  /** The app sends `message` as its packet number `index` to the channel of `args`. */
  const tell = (args, index, message) => {
    const id = Number(/^__CHANNEL__:(\d+)$/.exec(args.onProgress)[1]);
    assert.ok(callbacks.has(id), 'the page no longer listens');
    callbacks.get(id)(message === undefined ? { index, end: true } : { index, message });
  };
  /** What the app does to ask the page before it leaves the Workspace (leaving.rs). */
  const leaves = (detail) =>
    listeners.filter(([type]) => type === 'infall-leaving').forEach(([, fn]) => fn({ detail }));
  return { sendMove: window.infallDesktop.sendMove, calls, tell, window, leaves };
}

const never = () => new Promise(() => {});

/** What `promise` was rejected with. */
async function failure(promise) {
  const error = await promise.then(
    (value) => assert.fail('resolved with ' + JSON.stringify(value)),
    (error) => error
  );
  assert.ok(error instanceof Error);
  assert.ok(!String(error.stack).includes(TICKET), 'the ticket is in the error');
  return error;
}

/** What the app was told when it asked page `p` to leave. */
async function told(p, detail) {
  p.leaves(detail);
  await new Promise((resolve) => setTimeout(resolve, 10));
  return p.calls.splice(0).map(([command, args]) => [command, args.ticket, args.lost]);
}

async function leaving() {
  const p = page({ leaving_said: async () => null });
  // A page from before it could say, also one that has something else there.
  assert.deepEqual(await told(p, 1), [['leaving_said', 1, null]]);
  for (const other of [{}, { leave: 7 }, 'x']) {
    p.window.__infallUnsent = other;
    assert.deepEqual(await told(p, 2), [['leaving_said', 2, null]]);
  }
  // What it says, as the app needs it. Anything but a clear "nothing" is "something".
  for (const [says, lost] of [
    [async () => ({ lost: false }), false],
    [() => ({ lost: false }), false],
    [async () => ({ lost: true }), true],
    [async () => undefined, true],
    [async () => ({}), true],
    [async () => ({ lost: 'no' }), true],
    [() => Promise.reject(new Error('the page')), true],
    [
      () => {
        throw new Error('the page');
      },
      true
    ]
  ]) {
    p.window.__infallUnsent = { leave: says };
    assert.deepEqual(await told(p, 3), [['leaving_said', 3, lost]]);
  }
  // Asked on the page's own object, each time.
  p.window.__infallUnsent = {
    words: 0,
    async leave() {
      return { lost: ++this.words > 1 };
    }
  };
  assert.deepEqual(await told(p, 4), [['leaving_said', 4, false]]);
  assert.deepEqual(await told(p, 5), [['leaving_said', 5, true]]);
  // Not a number of the app's: nobody asked.
  assert.deepEqual(await told(p, undefined), []);
  assert.deepEqual(await told(p, '6'), []);
  // One that never answers says nothing: the app has its own limit.
  p.window.__infallUnsent = { leave: never };
  assert.deepEqual(await told(p, 7), []);
}

async function main() {
  await leaving();

  // The answer comes back whatever its status, and the progress in order.
  {
    const seen = [];
    const p = page({
      move_send: async (args) => {
        p.tell(args, 0, [1, 10]);
        p.tell(args, 2, [10, 10]);
        p.tell(args, 1, [5, 10]); // late: an older one never wins
        p.tell(args, 3);
        return { status: 409, body: { error: { code: 'not_empty' } } };
      }
    });
    const answer = await p.sendMove({ ticket: TICKET, onProgress: (...of) => seen.push(of) });
    assert.deepEqual(answer, { status: 409, body: { error: { code: 'not_empty' } } });
    assert.deepEqual(seen, [[1, 10], [10, 10]]);
    const [command, args] = p.calls[0];
    assert.equal(command, 'move_send');
    assert.deepEqual(Object.keys(args).sort(), ['id', 'key', 'onProgress', 'ticket']);
    assert.equal(args.ticket, TICKET);
    assert.match(args.id, /^[a-z0-9]{8,64}$/);
  }

  // What the app refuses: its sentence, and `sent` only when the whole file went out.
  for (const [said, message, sent] of [
    [{ message: 'No room.', sent: false }, 'No room.', undefined],
    [{ message: 'No answer.', sent: true }, 'No answer.', true],
    ['Not allowed.', 'Not allowed.', undefined],
    [undefined, 'The file could not be sent. Try again.', undefined]
  ]) {
    const error = await failure(page({ move_send: () => Promise.reject(said) }).sendMove({ ticket: TICKET }));
    assert.equal(error.message, message);
    assert.equal(error.sent, sent);
  }

  // Without a ticket nothing is asked of the app.
  for (const options of [undefined, {}, { ticket: '' }, { ticket: 7 }]) {
    const p = page({ move_send: never });
    await failure(p.sendMove(options));
    assert.deepEqual(p.calls, []);
  }

  // Stopped in time: rejected at once, without waiting for the request to end.
  {
    const p = page({ move_send: never, move_send_stop: async () => true });
    const stop = new AbortController();
    const sent = p.sendMove({ ticket: TICKET, signal: stop.signal });
    stop.abort();
    const error = await failure(sent);
    assert.match(error.message, /stopped/);
    assert.equal(error.sent, undefined);
    assert.deepEqual(p.calls.map(([command]) => command), ['move_send', 'move_send_stop']);
    assert.equal(p.calls[1][1].id, p.calls[0][1].id);
    assert.ok(!('ticket' in p.calls[1][1]));
  }

  // Too late, or the app could not be asked: the answer is still waited for.
  for (const stops of [async () => false, () => Promise.reject('Not allowed.')]) {
    let answer;
    const p = page({ move_send: () => new Promise((resolve) => (answer = resolve)), move_send_stop: stops });
    const stop = new AbortController();
    const sent = p.sendMove({ ticket: TICKET, signal: stop.signal });
    stop.abort();
    await new Promise((resolve) => setTimeout(resolve, 5));
    answer({ status: 200, body: null });
    assert.deepEqual(await sent, { status: 200, body: null });
  }

  // Stopped before it was asked for; and after it is over the signal asks nothing.
  {
    const p = page({ move_send: async () => ({ status: 200, body: {} }), move_send_stop: async () => true });
    await failure(p.sendMove({ ticket: TICKET, signal: AbortSignal.abort() }));
    assert.deepEqual(p.calls, []);
    const stop = new AbortController();
    await p.sendMove({ ticket: TICKET, signal: stop.signal });
    stop.abort();
    assert.deepEqual(p.calls.map(([command]) => command), ['move_send']);
  }

  // A page whose own listener fails gets its answer all the same.
  {
    const p = page({
      move_send: async (args) => {
        p.tell(args, 0, [1, 1]);
        return { status: 200, body: {} };
      }
    });
    const said = console.error;
    console.error = () => {};
    const answer = await p.sendMove({
      ticket: TICKET,
      onProgress: () => {
        throw new Error('the page');
      }
    });
    console.error = said;
    assert.equal(answer.status, 200);
  }
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
