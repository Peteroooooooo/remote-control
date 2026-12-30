import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { stripTypeScriptTypes } from 'node:module';
import { runInNewContext } from 'node:vm';
import { computePinchPanStep, computeVideoRect, mapScreenToStream, NativeTapTracker, Offset } from '../../entry/src/main/ets/v2/ui/CoordinateMapping';
import { HINT_LOCKED } from '../../entry/src/main/ets/v2/model/Models';
import { charToScan, desktopKeyRoute, DesktopKeyRoute, hasTypingKeyboard, macPhysicalScan, MetaKeyCapture, OhosKeyboardType, MORPH_DRAFT_SENTINEL, MorphImeMode, Scan } from '../../entry/src/main/ets/v2/ui/KeyboardCatalog';
import { encodeTouchContact } from '../../entry/src/main/ets/v2/input/TouchWire';

// Run the production adapters without loading ArkUI components/decorated models in Node.
// Only SDK event values and the outgoing endpoints are supplied by this boundary test.
const root = new URL('../../entry/src/main/ets/v2/', import.meta.url);
function declaration(file: string, kind: string, name: string): string {
  const src = readFileSync(new URL(file, root), 'utf8');
  const start = src.indexOf(`export ${kind} ${name}`);
  assert.notEqual(start, -1, name);
  const end = src.indexOf('\n}', start);
  assert.notEqual(end, -1, name);
  return src.slice(start + 'export '.length, end + 2);
}

const KeyCode = {
  KEYCODE_BACK: 2, KEYCODE_A: 2017, KEYCODE_Z: 2042, KEYCODE_ESCAPE: 2070, KEYCODE_NUMPAD_1: 2104,
  KEYCODE_DPAD_UP: 2012, KEYCODE_DPAD_DOWN: 2013, KEYCODE_DPAD_LEFT: 2014, KEYCODE_DPAD_RIGHT: 2015,
};
const KeySource = { Unknown: 0, Keyboard: 1 };
const KeyType = { Down: 0, Up: 1 };
const adapters = [
  declaration('input/GamepadMap.ts', 'class', 'GamepadKeyCode'),
  declaration('input/GamepadController.ets', 'function', 'harmonyKeyCodeToGamepad'),
  declaration('ui/RemoteKeyboard.ets', 'function', 'harmonyKeyCodeToScan'),
  declaration('ui/RemoteKeyboard.ets', 'function', 'dispatchDesktopKey'),
].join('\n');
const dispatch = runInNewContext(stripTypeScriptTypes(adapters) + '\ndispatchDesktopKey',
  { charToScan, desktopKeyRoute, DesktopKeyRoute, Scan, KeySource, KeyType, KeyCode });

function device(type: number, keyboard: boolean, joystick: boolean) {
  return { keyboardType: type, hasKeyboardSource: keyboard, hasJoystickSource: joystick, isVirtual: false };
}
const devices = new Map([[0, device(OhosKeyboardType.Alphabetic, true, false)],
  [8, device(OhosKeyboardType.Unknown, false, true)], [4, device(OhosKeyboardType.Digital, false, false)]]);

function deliver(deviceId: number, keyCode: number, type: number, keySource = KeySource.Unknown) {
  const calls: unknown[][] = [];
  const consumed = dispatch({ deviceId, keyCode, type, keySource }, devices,
    (scan: number, down: boolean) => { calls.push(['scan', scan, down]); },
    (id: number, button: number, down: boolean) => { calls.push(['pad', id, button, down]); return true; });
  return { consumed, calls };
}

test('SDK-coded keyboard, keypad and physical Esc send a single down/up; system and unmapped events stay local', () => {
  for (const [id, code, scan] of [[0, 2017, 0x1e], [0, 2070, Scan.ESC], [4, KeyCode.KEYCODE_NUMPAD_1, 0x4f]]) {
    for (const source of [KeySource.Keyboard, KeySource.Unknown]) {
      for (const type of [KeyType.Down, KeyType.Up]) {
        assert.deepEqual(deliver(id, code, type, source), { consumed: true, calls: [['scan', scan, type === KeyType.Down]] });
      }
    }
  }
  for (const code of [2, 16, 17, 18, 22, 9999]) {
    for (const id of [0, 8]) assert.deepEqual(deliver(id, code, KeyType.Down), { consumed: false, calls: [] });
  }
  assert.deepEqual(deliver(0, 2017, -1), { consumed: false, calls: [] });
  assert.deepEqual(deliver(55, 2017, KeyType.Up), { consumed: false, calls: [] });
});

test('all four SDK D-pad and thirteen supported BUTTON_* events reach only their canonical slot/button', () => {
  const bindings = [
    [2012, 19], [2013, 20], [2014, 21], [2015, 22],
    [2301, 96], [2302, 97], [2304, 99], [2305, 100], [2307, 102], [2308, 103], [2309, 104], [2310, 105],
    [2311, 109], [2312, 108], [2313, 110], [2314, 106], [2315, 107], // SELECT, START, MODE, THUMBL, THUMBR
  ];
  for (const [code, button] of bindings) {
    for (const type of [KeyType.Down, KeyType.Up]) {
      assert.deepEqual(deliver(8, code, type), { consumed: true, calls: [['pad', 8, button, type === KeyType.Down]] });
    }
  }
});

function componentMethods(file: string, signatures: string[], bindings: object) {
  const src = readFileSync(new URL('ui/' + file + '.ets', root), 'utf8');
  const methods = signatures.map(sig => {
    const start = src.indexOf('\n  ' + sig);
    assert.notEqual(start, -1, sig);
    const end = src.indexOf('\n  }', start + 1);
    assert.notEqual(end, -1, sig);
    return src.slice(start, end + 4);
  });
  return runInNewContext(stripTypeScriptTypes('new class {' + methods.join('\n') + '\n}'), bindings);
}

test('local owners never dispatch; hotplug resets pending/automatic IME but preserves manual Direct', () => {
  const screen = componentMethods('FullscreenScreen', ['get desktopOwnsKeys(', 'get desktopInteractive(', 'get isImeActive(',
    'get isSheetCoveringDesktop(', 'get lockOverlayVisible(', 'private handleDesktopKey(', 'private sendHardwareKey(',
    'onTypingKeyboardChanged(', 'private resetAutoIme(', 'private closeAutoIme('], {
    HINT_LOCKED, MorphImeMode, AppLayer: { Fullscreen: 2 }, dispatchDesktopKey: dispatch, KeyType, macPhysicalScan,
  });
  const sent: unknown[][] = [];
  const syncCalls: Array<boolean | undefined> = [];
  const transitions: string[] = [];
  Object.assign(screen, { sentScans: new Map(), store: {
    get canSendSessionInput() { return screen.env.pageVisible && screen.isConnected; },
    layer: 2, remoteLocked: true, remoteCanUnlock: true, sendKey: (...args: unknown[]) => sent.push(args) },
    env: { pageVisible: true }, isConnected: true, imeHeightVp: 0, autoImeAnchor: null, autoImeOpenedBar: false,
    hasHardwareKeyboard: true, inputDevices: devices, recomputeImeLift() {},
    syncAutoImeSetup(clearDismissed?: boolean) { syncCalls.push(clearDismissed); },
    transitionIme(intent: string) { transitions.push(intent); },
    closeInputBar() { screen.morphImeMode = MorphImeMode.None; } });
  const event = { deviceId: 0, keyCode: 2017, keySource: KeySource.Keyboard, type: KeyType.Up };
  for (const mode of [MorphImeMode.Direct, MorphImeMode.Draft]) {
    screen.morphImeMode = mode;
    assert.equal(screen.handleDesktopKey(event), false);
    screen.onTypingKeyboardChanged();
    assert.equal(screen.morphImeMode, mode);
  }
  screen.morphImeMode = MorphImeMode.None;
  for (const localFlag of ['menuExpanded', 'unlockDialogOpen', 'appModalVisible', 'draftFocused']) {
    screen[localFlag] = true;
    assert.equal(screen.handleDesktopKey(event), false);
    screen[localFlag] = false;
  }
  screen.env.pageVisible = false;
  assert.equal(screen.handleDesktopKey(event), false);
  screen.env.pageVisible = true;
  screen.isConnected = false;
  assert.equal(screen.handleDesktopKey(event), false);
  assert.deepEqual(sent, []);
  screen.isConnected = true;
  assert.equal(screen.handleDesktopKey(event), true);
  assert.deepEqual(sent, [[0x1e, false]]);

  syncCalls.length = 0;
  transitions.length = 0;
  screen.autoImeAnchor = { x: 0.1, y: 0.2 };
  screen.autoImeOpenedBar = false;
  screen.morphImeMode = MorphImeMode.Direct;
  screen.onTypingKeyboardChanged();
  assert.equal(screen.autoImeAnchor, null);
  assert.equal(screen.morphImeMode, MorphImeMode.None);
  assert.deepEqual(syncCalls, [true]);
  assert.deepEqual(transitions, ['hide']);

  syncCalls.length = 0;
  screen.hasHardwareKeyboard = false;
  screen.onTypingKeyboardChanged();
  assert.deepEqual(syncCalls, [undefined]);
});

test('hasTypingKeyboard ignores built-in unknown key devices and only matches non-virtual alphabetic keyboards', () => {
  const builtinKeys = new Map([
    [0, device(OhosKeyboardType.Unknown, true, false)], // power/volume/fingerprint GPIO keys
    [4, device(OhosKeyboardType.Digital, true, false)],
    [8, device(OhosKeyboardType.Unknown, false, true)],
    [9, { keyboardType: OhosKeyboardType.Alphabetic, hasKeyboardSource: true, hasJoystickSource: false, isVirtual: true }],
  ]);
  assert.equal(hasTypingKeyboard(builtinKeys), false);

  const withPhysical = new Map(builtinKeys);
  withPhysical.set(10, device(OhosKeyboardType.Alphabetic, true, false));
  assert.equal(hasTypingKeyboard(withPhysical), true);
});

const KEYBOARD = 5;
const MOUSE = 6;
const chordScans: Record<number, number> = { 2019: 0x2E, 2072: Scan.CTRL, 2076: Scan.WIN };

function keyScreen(canInterceptKeys: boolean, hostMac: boolean) {
  const screen = componentMethods('FullscreenScreen', ['private handleDesktopKey(', 'private handleDivertedKey(',
    'private sendHardwareKey(', 'onInputDevicesChanged('], { KeyType, macPhysicalScan,
    harmonyKeyCodeToScan: (code: number) => chordScans[code] ?? 0,
    dispatchDesktopKey: (event: { keyCode: number; type: number }, _devices: unknown,
      onKey: (scan: number, down: boolean) => void) => {
      onKey(chordScans[event.keyCode], event.type === KeyType.Down);
      return true;
    } });
  const sent: [number, boolean][] = [];
  const calls: boolean[] = [];
  Object.assign(screen, { canInterceptKeys, desktopOwnsKeys: true, inputDevices: new Map([[KEYBOARD, {}]]),
    sentScans: new Map(), keyboardId: -1,
    store: { hostMac, sendKey: (scan: number, down: boolean) => sent.push([scan, down]) },
    metaCapture: new MetaKeyCapture((on: boolean) => { calls.push(on); return true; }) });
  return { screen, sent, calls };
}

test('Meta chords divert to a Mac host as Command only when the app may intercept keys', () => {
  for (const [canInterceptKeys, hostMac, meta, ctrl] of [
    [true, true, Scan.CTRL, Scan.WIN],
    [true, false, Scan.WIN, Scan.CTRL],
    [false, true, Scan.WIN, Scan.CTRL],
  ] as [boolean, boolean, number, number][]) {
    const { screen, sent, calls } = keyScreen(canInterceptKeys, hostMac);
    screen.handleDesktopKey({ keyCode: 2076, type: KeyType.Down });
    if (canInterceptKeys) {
      screen.handleDivertedKey(2019, true);
      screen.handleDivertedKey(16, true); // volume has no scan
      screen.handleDivertedKey(16, false);
      screen.handleDivertedKey(2019, false);
      screen.handleDivertedKey(2076, false);
      assert.deepEqual(sent, [[meta, true], [0x2E, true], [0x2E, false], [meta, false]]);
      assert.deepEqual(calls, [true, false]);
    } else {
      screen.handleDesktopKey({ keyCode: 2076, type: KeyType.Up });
      assert.deepEqual(sent, [[meta, true], [meta, false]]);
      assert.deepEqual(calls, []);
    }
    sent.length = 0;
    screen.handleDesktopKey({ keyCode: 2072, type: KeyType.Down });
    assert.deepEqual(sent, [[ctrl, true]]);
  }
});

test('a key held while the host turns out to be a Mac is released with the scan it was pressed with', () => {
  const { screen, sent } = keyScreen(true, false);
  screen.handleDesktopKey({ keyCode: 2072, type: KeyType.Down });
  (screen.store as { hostMac: boolean }).hostMac = true;
  screen.handleDesktopKey({ keyCode: 2072, type: KeyType.Down }); // auto-repeat
  screen.handleDesktopKey({ keyCode: 2072, type: KeyType.Up });
  screen.handleDesktopKey({ keyCode: 2072, type: KeyType.Down });
  assert.deepEqual(sent, [[Scan.CTRL, true], [Scan.CTRL, true], [Scan.CTRL, false], [Scan.WIN, true]]);
});

test('unplugging the keyboard mid-chord releases exactly the keys it held, once; other devices change nothing', () => {
  const { screen, sent, calls } = keyScreen(true, true);
  screen.onInputDevicesChanged();
  assert.deepEqual(sent, []);
  screen.handleDesktopKey({ keyCode: 2076, type: KeyType.Down, deviceId: KEYBOARD });
  screen.handleDivertedKey(2019, true);
  sent.length = 0;
  for (const attached of [[KEYBOARD, MOUSE], [KEYBOARD]]) {
    Object.assign(screen, { inputDevices: new Map(attached.map(id => [id, {}])) });
    screen.onInputDevicesChanged();
  }
  assert.deepEqual(sent, []); // a mouse came and went while the chord was held
  assert.deepEqual(calls, [true]);
  Object.assign(screen, { inputDevices: new Map([[MOUSE, {}]]) });
  screen.onInputDevicesChanged();
  assert.deepEqual(sent, [[Scan.CTRL, false], [0x2E, false]]);
  assert.deepEqual(calls, [true, false]);
  screen.handleDivertedKey(2019, false); // still queued when the capture ended
  screen.onInputDevicesChanged();
  assert.equal(sent.length, 2);
});

test('Direct pre-IME handles only system Back; preview edits, accepted text and explicit submit use distinct paths', () => {
  const source = readFileSync(new URL('ui/RemoteKeyboard.ets', root), 'utf8');
  const debounce = Number(/const IME_ENTER_DEBOUNCE_MS: number = (\d+);/.exec(source)![1]);
  let now = 1000;
  const sink = componentMethods('RemoteKeyboard', ['private handleSystemBack(', 'private handleTextChange(',
    'private stripSentinel(', 'private resetToSentinel(', 'private submitEnter('],
    { KeyCode, KeyType, Scan, MORPH_DRAFT_SENTINEL, IME_ENTER_DEBOUNCE_MS: debounce, Date: { now: () => now } });
  const sent: unknown[][] = [];
  Object.assign(sink, { effectivelyActive: true, lastImeEnterMs: 0, buffer: MORPH_DRAFT_SENTINEL, placeCaretAtEnd() {},
    onCommitText: (...args: unknown[]) => sent.push(['text', ...args]),
    onKey: (scan: number) => sent.push(['key', scan]), onBackPressedPreIme: () => sent.push(['back']) });
  for (const code of [2050, 2054, 2055, 2070, 2012, 2013, 2014, 2015]) {
    for (const type of [KeyType.Down, KeyType.Up]) assert.equal(sink.handleSystemBack({ keyCode: code, type }), false);
  }
  sink.modifierActive = true;
  for (const preview of ['n', 'ni', 'n']) {
    sink.handleTextChange(MORPH_DRAFT_SENTINEL + preview, { value: preview });
  }
  assert.deepEqual(sent, []);
  sink.submitEnter(); // Explicit Submit commits the pending preview and Enter together.
  now += debounce - 1;
  sink.submitEnter();
  assert.deepEqual(sent, [['text', 'n', true]]);
  now += 1;
  sink.handleTextChange(MORPH_DRAFT_SENTINEL + '你', { value: '' });
  sink.handleTextChange(MORPH_DRAFT_SENTINEL);
  sink.submitEnter();
  sink.handleTextChange('');
  assert.equal(sink.handleSystemBack({ keyCode: 2, type: KeyType.Down }), true);
  assert.equal(sink.handleSystemBack({ keyCode: 2, type: KeyType.Up }), true);
  assert.deepEqual(sent, [['text', 'n', true], ['text', '你', false], ['key', Scan.ENTER], ['key', Scan.BACKSPACE], ['back']]);
});

test('desktop recovery waits a frame, coalesces requests and rechecks the owner after mounting', () => {
  const frames: { onFrame: () => void }[] = [];
  class DesktopFocusFrame { constructor(readonly onFrame: () => void) {} }
  const screen = componentMethods('FullscreenScreen', ['private scheduleDesktopFocus(', 'onDesktopOwnerChanged('],
    { DesktopFocusFrame });
  let focused = 0;
  Object.assign(screen, { mounted: true, desktopOwnsKeys: true,
    getUIContext: () => ({ postFrameCallback: (frame: DesktopFocusFrame) => frames.push(frame) }),
    gesturesController: { requestDesktopFocus: () => focused++ } });
  screen.scheduleDesktopFocus();
  screen.onDesktopOwnerChanged();
  assert.equal(focused, 0);
  assert.equal(frames.length, 1);
  screen.desktopOwnsKeys = false;
  frames.shift()!.onFrame();
  assert.equal(focused, 0);
  screen.desktopOwnsKeys = true;
  screen.onDesktopOwnerChanged();
  frames.shift()!.onFrame();
  assert.equal(focused, 1);
  screen.scheduleDesktopFocus();
  screen.mounted = false;
  frames.shift()!.onFrame();
  assert.equal(focused, 1);
  assert.equal(frames.length, 0);
});

test('height zero updates layout without dismissing the hardware-backed manual editor', () => {
  const sink = componentMethods('RemoteKeyboard', ['private readonly keyboardHeightListener ='], {});
  const heights: number[] = [];
  let dismissals = 0;
  Object.assign(sink, { effectivelyActive: true, lastKeyboardHeightVp: 200, hasHardwareKeyboard: true,
    onImeHeightChange: (height: number) => heights.push(height), onImeHiddenByUser: () => dismissals++ });
  sink.keyboardHeightListener(0);
  assert.deepEqual(heights, [0]);
  assert.equal(dismissals, 0);
  sink.hasHardwareKeyboard = false;
  sink.lastKeyboardHeightVp = 200;
  sink.keyboardHeightListener(0);
  assert.equal(dismissals, 1);
});

test('IME chord text belongs to the generation returned by the current native transition', () => {
  const screen = componentMethods('FullscreenScreen', ['private transitionIme(', 'private registerInputDomainListeners('], {});
  const calls: string[] = [];
  let listener!: (generation: number, text: string) => void;
  let generation = 20;
  Object.assign(screen, { desktopInteractive: true, imeGeneration: 0, fireModifierChordText: (s: string) => calls.push(s), store: {
    getActiveSessionToken: () => 7,
    dispatchJson: (payload: string) => {
      assert.deepEqual(JSON.parse(payload), { op: 'ime_transition', token: 7, intent: 'open_direct' });
      return { ok: true, generation: ++generation };
    },
    setImeChordTextListener: (fn: typeof listener) => { listener = fn; },
    setAutoImeListener() {}, setConfirmedTapListener() {}, setToggleKeyboardListener() {},
  } });
  screen.registerInputDomainListeners();
  screen.transitionIme('open_direct');
  listener(20, 'old'); listener(21, 'first');
  screen.transitionIme('open_direct');
  listener(21, 'late'); listener(22, 'second');
  screen.desktopInteractive = false;
  listener(22, 'covered');
  assert.deepEqual(calls, ['first', 'second']);
});

test('drafts clear only after the active Rust editor accepts them and Direct uses the new generation', () => {
  const view = componentMethods('FullscreenScreen', ['private transitionIme(', 'private sendDraftToRemote(', 'private commitDirect('],
    { MORPH_DRAFT_SENTINEL, MorphImeMode, RC_IME_SEND_DRAFT: 8, RC_IME_SEND_DRAFT_ENTER: 9, RC_IME_FINALIZE: 5, RC_IME_ENTER: 7 });
  const edits: unknown[][] = [];
  let gen = 20;
  let ok = false;
  let status = -1;
  const draft = '你\t好\n🌞';
  Object.assign(view, { desktopInteractive: true, draftText: draft, morphImeMode: MorphImeMode.Direct, store: {
    getActiveSessionToken: () => 7,
    dispatchJson: () => ({ ok, generation: ++gen }),
    imeEdit: (...args: unknown[]) => { edits.push(args); return status; },
  } });
  view.sendDraftToRemote(draft, false);
  assert.equal(view.draftText, draft);
  assert.deepEqual(edits, []);
  ok = true;
  view.sendDraftToRemote(draft, false);
  assert.equal(view.draftText, draft);
  status = 0;
  view.sendDraftToRemote(draft, true);
  assert.equal(view.draftText, MORPH_DRAFT_SENTINEL);
  view.commitDirect('x', true);
  view.desktopInteractive = false;
  view.commitDirect('ignored', false);
  assert.deepEqual(edits, [[8, 22, draft], [9, 24, draft], [5, 25, 'x'], [7, 25, '']]);
});

test('blocked and letterbox touches never send orphan frames, accepted taps probe once after UP', () => {
  const TouchType = { Down: 1, Move: 2, Up: 3, Cancel: 4 };
  const g = componentMethods('FullscreenGestures', ['private handleNativeMultiTouch('], {
    Offset, TouchType, SourceTool: { Finger: 1 }, nsToMs: (t: number) => t,
    touchPhaseCode: (phase: number) => phase, clampNumber: (n: number) => n,
    encodeTouchContact, TOUCH_WIRE_MAX_WORDS: 40,
  });
  const events: string[] = [];
  Object.assign(g, { suppressedNativeTouchIds: new Set(), nativeTapTracker: new NativeTapTracker(8),
    liveMapToStream: (p: Offset) => p.x < 0 ? null : [0.5, 0.5], isTouchBlocked: (id: number) => id === 1,
    onCapsuleDimmed() {}, onUserAdjustedViewport() {}, requestFocusIfAllowed() {}, hasHardwareModifiers: () => false,
    onSendTouchFrame: (words: Int32Array) => {
      assert.equal(words.length % 4, 0);
      events.push('phase ' + words[1]);
    },
    onNativeTapConfirmed: () => events.push('probe'), onLastTapNormChange() {} });
  for (const [id, x] of [[1, 10], [2, -1], [2, 42]]) {
    for (const type of [1, 2, 3]) {
      const touch = { id, x, y: 10, type };
      g.handleNativeMultiTouch({ type, timestamp: type, sourceTool: 1, changedTouches: [touch], touches: [touch] });
    }
  }
  assert.deepEqual(events, ['phase 1', 'phase 2', 'phase 3', 'probe']);
});

test('local multi-touch frames use the four-field RcTouchContact ABI', () => {
  const TouchType = { Down: 1, Move: 2, Up: 3, Cancel: 4 };
  const g = componentMethods('FullscreenGestures', ['private handleTouchEvent('], {
    SourceType: { Mouse: 6 }, TouchType, SourceTool: { Finger: 1 },
    RC_LOCAL_SURFACE_PHASE: 0x80, touchPhaseCode: (type: number) => type,
    clampNumber: (value: number) => value,
    encodeTouchContact, TOUCH_WIRE_MAX_WORDS: 40,
  });
  const frames: number[][] = [];
  Object.assign(g, {
    gesturesEnabled: true, externalMouseActive: false, nativeInteractive: false,
    suppressedTouchIds: new Set(), swallowUntilUp: false, menuExpanded: false,
    surfaceBound: true, containerW: 800, containerH: 600,
    store: { getActiveSessionToken: () => 7, feedLocalTouch: (words: number[]) => frames.push(Array.from(words)) },
    handleStylusTouch: () => false, isTouchBlocked: () => false, onExternalMouseActiveChange() {},
    onCapsuleDimmed() {}, onUserAdjustedViewport() {}, onMenuExpandedChange() {},
    requestFocusIfAllowed() {}, nextClockMs: (now: number) => now, tickSurface() {},
  });
  const touches = [
    { id: 3, x: 200, y: 240, type: TouchType.Down },
    { id: 7, x: 600, y: 360, type: TouchType.Down },
  ];
  g.handleTouchEvent({ source: 1, type: TouchType.Down, changedTouches: touches, touches });
  assert.deepEqual(frames, [[3, 0x81, 16384, 26214, 7, 0x81, 49151, 39321]]);
});

test('touch wire encoder normalizes the shared ABI tuple', () => {
  assert.deepEqual(encodeTouchContact(-1, 0x81, 49151.4, 65536), [15, 0x81, 49151, 65535]);
});

test('surface binding uses aspect-fitted coordinates and the required Rust precision_hover field', () => {
  const g = componentMethods('FullscreenGestures', ['private surfaceView(', 'private syncInputSurface(', 'onViewportParamsChanged('],
    { computeVideoRect, clampNumber: (n: number) => n, TOUCH_SLOP_VP: 8 });
  let initial, update;
  Object.assign(g, { containerW: 800, containerH: 600, streamMeta: { width: 1920, height: 1080 },
    cursorMetaKind: 1, connected: true, gesturesEnabled: true, localZoom: 1, stopTickLoop() {},
    store: { getActiveSessionToken: () => 7, bindInputSurface: (config: object) => { initial = config; return true; },
      dispatchJson: (payload: string) => { update = JSON.parse(payload); } } });
  g.syncInputSurface();
  assert.equal(initial.view.video.x, 800);
  assert.equal(initial.view.video.y, 450);
  assert.equal(initial.view.precision_hover, true);
  Object.assign(g, { imeLiftY: -30, zoomScale: 1.5, cursorMetaKind: 0 });
  g.onViewportParamsChanged();
  assert.equal(update.op, 'input_surface_view');
  assert.equal(update.view.precision_hover, false);
  assert.equal(update.view.ime_lift_y, -30);
  assert.equal(update.view.zoom, 1.5);
});

test('trackpad ticks update the Rust cursor and rejected ticks never zero the viewport', () => {
  const g = componentMethods('FullscreenGestures', ['private tickSurface(', 'private pollSnapshot(', 'private setLocalCursorNorm('],
    { clampNumber: (n: number) => n });
  let cursor: number[] = [];
  let status = 0;
  Object.assign(g, { surfaceBound: true, localZoom: 2, localPanX: 10, localPanY: 5, stopTickLoop() {}, stopVsync() {},
    clearTickTimer() {}, onDirectHoldArmedPos() {}, onCursorNormChange: (x: number, y: number) => { cursor = [x, y]; },
    store: { getActiveSessionToken: () => 7,
      tickFrame: () => ({ status, viewportScale: status ? 0 : 2, viewportPanX: 10, viewportPanY: 5 }),
      inputSurfaceSnapshot: () => ({ cursor: { x: 0.2, y: 0.8 } }) } });
  g.tickSurface(100);
  assert.deepEqual(cursor, [0.2, 0.8]);
  status = -1;
  g.tickSurface(110);
  assert.equal(g.localZoom, 2);
  assert.equal(g.surfaceBound, false);
});

test('the gesture adapter maps native taps through the lifted video and anchors a touchpad pinch', () => {
  const g = componentMethods('FullscreenGestures', ['private liveMapToStream(', 'private applyLocalPinchPan('],
    { computePinchPanStep, mapScreenToStream });
  Object.assign(g, { containerW: 800, containerH: 600, streamMeta: { width: 800, height: 600 },
    localZoom: 1, localPanX: 0, localPanY: 0, imeLiftY: -50, onViewportChange() {} });
  const from = new Offset(440, 250);
  const to = new Offset(460, 270);
  const before = g.liveMapToStream(from, false);
  assert.deepEqual(before, [0.55, 0.5]);
  assert.equal(g.liveMapToStream(new Offset(400, 560), false), null);
  g.applyLocalPinchPan(to, from, 200, 100);
  assert.equal(g.localZoom, 2);
  assert.deepEqual(g.liveMapToStream(to, false), before);
});
