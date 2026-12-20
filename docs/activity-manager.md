# Activity & ActivityManager Guide

Screens are Rust owners. The Rust application in `rust/crates/xp-ffi/src/app`
owns the current screen, retained parents, pending transition and result
delivery. `xp-ui::app::Application` holds the one activity stack
(`rust/crates/xp-ui/src/app/mod.rs:71-82`). Native `ActivityManager` is a
compatibility facade: it forwards navigation, state queries and render requests
into the Rust owner and keeps the physical render task, `RenderLock` and
completion notification (`src/activities/ActivityManager.h:25-101`).

| Aspect | Current owner |
|--------|---------------|
| Render task | One task created in `ActivityManager::begin` (`src/activities/ActivityManager.cpp:72-98`) |
| Render mutex | One `renderingMutex` in `ActivityManager`; use `RenderLock` |
| Screen stack | `xp-ui::app::Application` current and retained parents (`rust/crates/xp-ui/src/app/mod.rs:71-82`) |
| Current screen | A Rust owner value chosen by `App::create` (`rust/crates/xp-ffi/src/app/mod.rs:584`) |
| Navigation | Rust `Transition` queue drained by `Application::drain` (`rust/crates/xp-ui/src/app/mod.rs:18-45,262`) |
| Child results | Typed `ActivityResult` with `with_result` and `deliver_result` (`rust/crates/xp-ffi/src/app/mod.rs:167-195,1308,1410`) |
| Render request | `ActivityManager::requestUpdate` sends an event; `App::request` notifies or defers (`src/activities/ActivityManager.cpp:227-231`, `rust/crates/xp-ffi/src/app/mod.rs:532-547`) |

## Application owner and native facade

`xp-ui::app::Application` owns the current owner, retained parents and pending
transition. `ActivityManager::begin` builds the shipping platform from
`rustAppResources`, the runtime callbacks and `rustEpubResources`, then calls
`xp_app_init` (`src/activities/ActivityManager.cpp:72-75`). `ActivityManager::loop`
calls `xp_app_loop` (`src/activities/ActivityManager.cpp:124-135`), and the
render task calls `xp_app_render` under `RenderLock`
(`src/activities/ActivityManager.cpp:102-122`).

The EPUB session owns one Rust `ReaderBook` and `ReaderSection`. The Section
owns its incremental Chapter build. Chapters, Bookmarks and Toolbar read TOC
rows directly from the Rust book under resource access. Bookmark and progress
mapping also use that owner. The Rust-owned image extractor borrows the stable
ReaderBook allocation. Exit detaches the extractor, drops Section and destroys
the ReaderBook. Normal host sessions use the same ownership path. Only explicit
native comparison fixtures register a facade and check its close lifetime. See
[Reader book ownership](contributing/rust.md#reader-book-ownership).

```text
Main task -> ActivityManager::loop -> xp_app_loop -> Rust driver
                                     current: one Rust owner
                                     parents: retained owners
                                     pending: Push / Pop / Replace / Sleep
                                     render request -> shared native render task
                                                  -> xp_app_render -> current owner
```

The driver and EPUB reader use the [loop sampling contract](contributing/rust-ui.md#loop-sampling).
The native input-source table address is stable; its query context is built per
call. Gesture results remain consumable within a frame; screen code must not
cache those results across consumers.

## Launching a screen

`App::create` maps a launch kind to a typed Rust owner and returns `None` when
the owner allocation fails (`rust/crates/xp-ffi/src/app/mod.rs:584`). A native
caller reaches that path through an `ActivityManager` method such as
`goToReader`, `goToSettings` or `goHome`, which sends `xp_app_event`
(`src/activities/ActivityManager.cpp:136-181`). The application handles the
event and either queues a replacement or calls `App::navigate`
(`rust/crates/xp-ffi/src/app/mod.rs:1871-1901`). `App::navigate` creates the
next owner, returns `false` on failure, and otherwise replaces the current
screen (`rust/crates/xp-ffi/src/app/mod.rs:762-787`).

There is no native activity factory and no native adoption callback in the
shipping platform. `XpAppPlatform` contains only the resource, runtime and EPUB
leaves (`rust/crates/xp-ffi/include/xp_app.h:534-541`). The legacy fixture
table is compiled only under `XP_APP_TEST`
(`rust/crates/xp-ffi/include/xp_app.h:291-307`). All screen state, input policy
and result types belong to the Rust owner.

## Starting a child from a Rust owner

A Rust owner constructs the typed child owner first. For a launch ID it calls
`App::create` and returns on `None` before resetting input or changing
navigation. It then resets input and queues `Transition::Push(owner)` on the
application (`rust/crates/xp-ffi/src/app/settings.rs:205-214`). The loop drain
retains the parent and installs the child under RenderLock
(`rust/crates/xp-ui/src/app/mod.rs:236-258`).

On pop, `Application::pop` takes the result under the render guard, exits and
drops the child, restores and publishes the parent, releases the guard, then
delivers the result to the parent
(`rust/crates/xp-ui/src/app/mod.rs:183-215`). The FFI layer implements
`with_result` and `deliver_result` with typed `ActivityResult` variants
(`rust/crates/xp-ffi/src/app/mod.rs:1308,1410`). A result-free dismissal is
`ActivityResult::Dismissed`, separate from cancellation and from typed child
data (`rust/crates/xp-ffi/src/app/mod.rs:167-195`).

The continuation holds no navigation borrow across a native callback. Handlers
may enqueue another pop or replacement. Result storage stays alive until
delivery returns; a handler must copy borrowed text it keeps. The generic
[`Application::pop`](../rust/crates/xp-ui/src/app/mod.rs#L183-L215) requests a
parent render if no transition was queued.

For Definition, `with_result` copies the cancelled flag into an owned
`ReaderChildResult::DefinitionClosed` result before the child is destroyed
(`rust/crates/xp-ffi/src/app/definition.rs:123-133`). Selection processing
releases temporary Pages and checks history depth and heap capacity before it
copies the text (`rust/crates/xp-ffi/src/app/epub/children/definition_navigation.rs:93-139`).
See [Definition ownership](contributing/rust-ui.md#reader-child-ownership) for
the resource and result lifetimes.

## RustActivityAdapter and native presentation helpers

`RustActivityAdapter` is the remaining C++ `Activity` adapter for host
fixtures. It supplies the model lock, scene-gate publication, input sampling
and loop/render path for those fixtures (`src/activities/RustActivityAdapter.h:14`,
`src/activities/RustActivityAdapter.cpp:88,100,130`). No shipping screen derives
from it. Its static band helpers serve the native presentation code on the X3
band path: `replayFrame` (`src/activities/RustActivityAdapter.cpp:257`),
`preparePaintedList` (`src/activities/RustActivityAdapter.cpp:362`) and
`captureDialogUnderlay` (`src/activities/RustActivityAdapter.cpp:389`).

Native presentation helpers are resource and band adapters under Rust owners.
They do not own navigation or screen state. `ListBandPresentation`
(`src/components/ListBandPresentation.h:80`) records and replays list bands.
`SimpleScreenPresentation` (`src/components/SimpleScreenPresentation.h:19`)
paints native chrome and resources. Sleep leaves live in `SleepDisplay.cpp`,
`SleepFiles.cpp` and `SleepRows.cpp` (`src/activities/boot_sleep/SleepRows.cpp:7`).
Physical leaf tables live in `src/activities/RustAppResources.cpp:186`,
`src/activities/reader/RustEpubResources.cpp:1527`, `src/activities/settings/RustSettingsDrawing.cpp:9`,
`src/activities/settings/SettingsActivity.cpp:256`, `src/activities/plugins/PluginPhysical.cpp:53`, `src/activities/home/FilesPhysical.cpp:16`,
`src/activities/library/LibraryPhysical.cpp:237`, `src/activities/CatalogPhysical.cpp:144`,
`src/activities/network/WifiSelectionPhysical.cpp:107`, `src/activities/network/UsbPhysical.cpp:45` and `src/activities/reader/XtcPhysical.cpp:445`.

## Scene admission and list preparation

Reader-list owners share admission and list preparation through
`xp_ui::runtime::SceneGate`, `next_capacity` and
`reader_chrome::runtime::ListRequest`. `RustActivityAdapter` calls the checked
`xp_ui_scene_gate_*` bridge (`src/activities/RustActivityAdapter.cpp:134,156,159,185`);
Rust owners call the typed functions directly. Keep the four-byte gate in the
owner and command/hit buffers in its render storage. A failed scene suppresses
activation until recovery and held-input release; a stale successful scene
requests repaint. Custom cancellation remains the screen's responsibility.

Gate mutation requires the caller's model lock; the gate provides no
synchronization. After any render, resource or text lock wait following
admission, check the gate again before acting: rendering may have rejected the
scene during the wait.

Rust-owned screens call `app::scene::paint`; native presentation helpers enter
the same Rust renderer through `GfxRenderer::drawUiScene` and `xp_ui_render`
(`lib/GfxRenderer/RustUiRenderer.cpp:122`,
`src/components/SimpleScreenPresentation.cpp:130`). The current target and
clear/text services are synchronous loans; resource callbacks retain their own
context. This does not transfer publication to the renderer.

List preparation does not paint or publish. Grow storage using the screen's
existing capacity sequence, releasing the old buffer before allocation and
retaining the request for a failed-allocation retry. Paint a completed scene,
release temporary resource loans in the caller's required order, then publish
under the model lock and perform the caller's refresh. Do not move scene scratch
into shared application dispatch or standardize refresh order across families.
This storage and preparation protocol is for reader lists. Keyboard allocates
replacement buffers before releasing old ones; keyboard and utility dialogs do
not use `ListRequest`. See [Shared scene and list policy](contributing/rust-ui.md#shared-scene-and-list-policy)
for the native and owned callers, theme sampling and retained native consumers.

Keep `xp_ui_scene_gate_*`, `xp_ui_command_next_capacity` and
`xp_ui_reader_theme_compose` while a native helper still calls them. Keep the
common commands/sampler file while a screen or native helper uses it.

## Technical details

### FreeRTOS task model

The firmware runs on an ESP32-C3, a single-core RISC-V microcontroller. FreeRTOS
provides cooperative and preemptive multitasking on this single core: only one
task executes at any moment, and the scheduler switches between tasks at yield
points (blocking calls, `vTaskDelay`, `taskYIELD`) or when a tick interrupt
promotes a higher-priority task.

There are two tasks relevant to the activity system:

```text
┌──────────────────────┐     ┌──────────────────────────┐
│ Main Task            │     │ Render Task              │
│ (Arduino loop)       │     │ (ActivityManager-owned)  │
│ Priority: 1          │     │ Priority: 1              │
│                      │     │                          │
│ Runs:                │     │ Runs:                    │
│ - gpio.update()      │     │ - ulTaskNotifyTake()     │
│ - xp_app_loop()      │     │   (blocks until notified)│
│ - pending actions    │     │ - RenderLock (mutex)     │
│ - sleep/power mgmt   │     │ - xp_app_render()        │
│ - requestUpdate ─────┼─────┼─► xTaskNotify()          │
│   (end of loop)      │     │                          │
└──────────────────────┘     └──────────────────────────┘
```

`ActivityManager::renderTaskLoop` waits for a notification, acquires
`RenderLock` and a power lock, applies the inversion setting, calls
`xp_app_render`, and wakes a waiting caller
(`src/activities/ActivityManager.cpp:102-122`). `ActivityManager::loop` runs the
Rust loop (`src/activities/ActivityManager.cpp:124-135`). Session entry and book
load run through the loop task's transition drain; render callbacks and
clipping sync have render-task call chains. Measure their stack minima
separately: the entry/load frame is not a render-frame cost. Rust Section builds
can progress over later loop ticks under resource access. The ReaderBook and
physical services must remain valid until the build or its cancellation
finishes; no mutable owner borrow survives a physical callback.

Both tasks run at priority 1. Since the ESP32-C3 is single-core, they alternate
execution: the main task runs `loop()`, then at the end of the loop iteration
notifies the render task if an update was requested. The render task wakes,
acquires the mutex, calls `xp_app_render`, releases the mutex, and blocks again.

Do not use `xTaskCreate` inside screens. If you have a use case that seems to
require a background task, open a discussion to propose a lifecycle-aware
`Worker` abstraction first.

### The render mutex and RenderLock

A single FreeRTOS mutex (`renderingMutex`) protects shared state between the
loop task and the render task. Any state read by render and written by loop must
be guarded.

`RenderLock` is an RAII wrapper (`src/activities/RenderLock.h`):

```cpp
class RenderLock {
  bool isLocked = false;
public:
  enum class Mode { Blocking, Try };
  explicit RenderLock(Mode mode = Mode::Blocking);
  explicit RenderLock(Activity&);  // same global mutex
  ~RenderLock();
  bool ownsLock() const;
  void unlock();
  static bool peek();
  static bool heldByCaller();
};
```

**Usage patterns:**

```cpp
// Protect state mutations that render reads.
void updateState() {
  RenderLock lock;
  state = newState;
}
requestUpdate();  // trigger render after the lock is released

// The render task passes RenderLock; it is held for the whole render.
void render(RenderLock&&) {
  renderer.clearScreen();
  renderer.drawText(..., stateString, ...);
  renderer.displayBuffer();
  // The RenderLock destructor releases the mutex.
}
```

**Critical rule**: Never call `requestUpdateAndWait()` while holding a
`RenderLock`. The render task needs the mutex to call `xp_app_render`, so
holding it while waiting for the render to complete is a deadlock:

```text
Main Task                    Render Task
──────────                   ───────────
RenderLock lock;             (blocked on mutex)
requestUpdateAndWait();
  → notify render task
  → block waiting for
    render to complete        → wakes up
                              → tries to acquire mutex
                              → DEADLOCK: main holds mutex,
                                waits for render; render
                                waits for mutex
```

`ActivityManager::requestUpdate` sends `XP_APP_RENDER_REQUESTED`
(`src/activities/ActivityManager.cpp:227-231`). The Rust application defers a
non-immediate request until the loop drains, or calls `notify_render` at once
for an immediate request (`rust/crates/xp-ffi/src/app/mod.rs:532-547`).

### requestUpdate() vs requestUpdateAndWait()

```text
requestUpdate(false)          requestUpdate(true)
─────────────────             ─────────────────
Sets the deferred flag.       Notifies render task
Render happens after          immediately.
the loop pass and             Render may start
ActivityManager checks        before the calling
the flag.                     function returns.
                              (Does NOT wait for
                              render to complete.)

requestUpdateAndWait()
──────────────────────
Notifies render task AND
blocks calling task until
render is done. Uses
FreeRTOS direct-to-task
notification on the
caller's task handle.
```

`requestUpdateAndWait()` uses `waitingTaskHandle`, notifies the render task and
waits for the render task to notify the caller
(`src/activities/ActivityManager.cpp:232-260`):

```text
Calling Task                 Render Task
────────────                 ───────────
requestUpdateAndWait()
  ├─ assert: not render task
  ├─ assert: not holding RenderLock
  ├─ store waitingTaskHandle
  ├─ xTaskNotify(renderTask)  → wakes render task
  └─ ulTaskNotifyTake() ─┐
     (blocked)           │    RenderLock lock;
                         │    xp_app_render();
                         │    // render complete
                         │    taskENTER_CRITICAL
                         │    waiter = waitingTaskHandle
                         │    waitingTaskHandle = nullptr
                         │    taskEXIT_CRITICAL
                         │    xTaskNotify(waiter) ───┐
                         │                           │
  ┌──────────────────────┘                           │
  │ (woken by notification) ◄────────────────────────┘
  └─ return
```

### Screen lifecycle through the application

Native `ActivityManager::popActivity` sends `XP_APP_POP`
(`src/activities/ActivityManager.cpp:136`). The application resets input and
queues `Transition::Pop` (`rust/crates/xp-ffi/src/app/mod.rs:1871-1874`). The
loop drain applies queued transitions, and replacement exits and drops the
current owner and retained parents under RenderLock before publishing the next
owner (`rust/crates/xp-ui/src/app/mod.rs:236-258,262-290`).

For push/pop navigation:

```text
Parent Rust owner: construct typed child -> queue Transition::Push(child)
  -> Parent::loop() returns; the loop drain applies Push:
  -> Rust retains parent in RenderLock and installs child
  -> unlock; child enter

Child Rust owner: return typed result or dismiss -> queue Transition::Pop
  -> the loop drain applies Pop:
  -> acquire RenderLock
  -> with_result takes the result before destruction
  -> exit and drop child
  -> Rust restores and publishes parent
  -> unlock
  -> deliver_result to parent
  -> request update if no transition was queued
```

A loop pass that returns before its drain (suppressed release, exclusive storage,
a Home gesture, the frontlight panel) defers the queued transition to a later
pass. The drain is the last navigation step of `App::activity_loop`
(`rust/crates/xp-ffi/src/app/mod.rs:824-832`) and `Application::drain` applies
the transition there (`rust/crates/xp-ui/src/app/mod.rs:262-290`).

### Common pitfalls

**Calling `finish()` and continuing to access `this`**: `Activity::finish` calls
`activityManager.popActivity()` (`src/activities/Activity.cpp:24`), which sends
`XP_APP_POP` (`src/activities/ActivityManager.cpp:136`). The application queues
`Transition::Pop` (`rust/crates/xp-ffi/src/app/mod.rs:1871-1874`) and destroys
the owner only when `Application::pop` runs (`rust/crates/xp-ui/src/app/mod.rs:183-215`).
This applies to the remaining C++ adapter and host fixtures. A Rust owner ends
its visit by queuing a pop; it does not destroy itself during the call.

**Modifying shared state without `RenderLock`**: If render reads a variable and
the loop writes it, the write must be under a `RenderLock`. Without it, render
could see a half-written value.

**Creating background tasks that outlive a screen**: Any FreeRTOS task created
for a screen must be deleted before the owner is destroyed. `ActivityManager`
does not track or clean up background tasks.

**Holding `RenderLock` across blocking calls**: The render task is blocked on the
mutex while you hold the lock. Keep critical sections short: acquire, mutate
state, release, then do blocking work.

```cpp
// WRONG: blocks render for the entire network call
void doNetworkStuff() {
  RenderLock lock;
  state = LOADING;
  auto result = http.get(url);
  state = DONE;
}

// CORRECT: release the lock before blocking
void doNetworkStuff() {
  {
    RenderLock lock;
    state = LOADING;
  }
  requestUpdate(true);
  auto result = http.get(url);
  {
    RenderLock lock;
    state = DONE;
  }
  requestUpdate();
}
```
