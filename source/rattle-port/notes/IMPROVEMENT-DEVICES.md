# Display, audio and input: source-only handoff

This is a candidate for Linux x86-64 SDL2. No build, launch, benchmark, shader compilation, hardware probe or proof was performed. No game rules, save fields or action records were changed.

## Display

`session/src/live.rt::Options::parse` accepts `--msaa 0|2|4|8` (default 0). `player_cli/src/lib.rt::HELP` exposes this plus the independent `--air-quality legacy|low|standard|enhanced` option. Quality selection does not compel MSAA. `desktop_session` selects the direct player constructor in `renderer/src/lib.rt`; the copy window, EGL offscreen capture and ordinary legacy/Studio desktop constructors have no multisample request. Copy explicitly reports a nonzero request as inapplicable. The desktop driver string records actual samples, not requested samples.

`platform/src/window.rt::gl_window_samples/open` requests the sample buffer before SDL window/context creation, checks actual buffers/samples and admits exactly the requested number. Failure drops any partially created texture, renderer, context/window and the acquired video-subsystem reference, then retries single-sample before the preexisting direct/copy policy. `GlCreation` resets process-global SDL GL creation attributes on every exit; no change is made to an existing render context. Creation assumes the application’s single event thread, not concurrent foreign window constructors. Matching dimensions, swap interval and render-mode restrictions continue to apply. Agent 2 guards legacy depth-copy overlays on actually multisampled surfaces, while Agent 3’s contact/directional approximations modify only the existing world shader’s RGB, not alpha or depth. No physical display quality or driver capability was established.

## Audio

`platform/src/native.rt` declares SDL device status, queue clear and GL attribute functions. `window.rt::Window::poll_audio` filters removal events by the current output ID and capture bit. `Playback` remains strict for diagnostic queue receipts. `LiveOutput` is the optional interactive owner, exported by `platform/src/lib.rt`: one active device, a six-tick/4,800-sample/9,600-byte live PCM cap, no retained missed blocks, one retry per deadline with one-to-eight-second backoff. On backlog it clears stale queued samples and submits the latest block. SDL may already hold hardware-buffered samples, which cannot be recalled. A removal, stopped status, or queue error closes the owned device. Delayed recovery reopens the default output; no recovery/spin/replay during pause. There is no claim this avoids all glitches or moves native open calls to a background thread.

`session/src/live.rt::AudioState` records visual feedback/captions from simulation events before best-effort output. Pausing, focus loss and failed exit-to-save clear hardware/software queues and pending sound tails; resume does not replay old sound. Device service time is excluded from the next simulation clock interval. `aero_app/src/lobby.rt::play` uses the same output policy, retaining its own focus and replay rules and excluding device service time from elapsed ticks. `sound/src/lib.rt` stays unchanged: deterministic PCM mix and offline exporters should not own or inspect hardware.

## Input

`Window::configure_controls` validates replacement keyboard and pad maps before publishing either; a changed keyboard map discards old held/edge interpretation. `platform/src/controller.rt::Controller::reconfigure` replaces only bindings, dead zone/sensitivity and the edge latch, never a connected controller handle. An identical configuration retains the existing latch. `EdgeState::merge` suppresses controller input until buttons, D-pad, triggers and steering/movement axes are neutral following a remap, physical reconnect, or focus loss. First neutral poll arms; only subsequent change is an action. Shutdown drops the controller and balances its subsystem reference. No device identity or local controls are persisted to a save.

## Cross-review

Seat 3 traced sample fallback, per-device removal, the combined queue limit, paused queues, retry, input latching and partial initialization. Its specific finding was that an overprovisioned sample count had been admitted; the source now requires equality, and Seat 3 reread it. Seat 6 inspected the capped contact field, receiving materials and alpha/depth path, safe camera basis and reduced-motion sky time. Neither reading establishes Rattle compiler acceptance, actual antialiasing, driver event delivery, physical audibility, input latency or throughput. These remain destination-only.
