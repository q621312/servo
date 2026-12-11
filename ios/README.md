# Servo iOS Browser

This directory is the iOS embedder/application workstream for the Servo engine in this repository.

## Target device and distribution

- Primary validation device: iPhone 12 mini (A14), iOS 16.2.
- Minimum OS target: keep iOS 15 compatibility under evaluation; do not raise the deployment target without a demonstrated dependency requirement.
- Distribution: unsigned TrollStore-installable `.tipa` only for device builds. Do not produce a normal App Store IPA or a jailbreak-only package.
- Release builds only for device artifacts; simulator builds may be used for compile and UI tests.

## Architecture

1. SwiftUI/UIKit owns browser chrome, navigation UI, tabs, history, bookmarks, downloads, settings, and iOS lifecycle integration.
2. Servo remains the web engine. Do not silently fall back to WKWebView.
3. A narrow C ABI boundary connects Swift to Servo. Prefer the existing `ffi/capi` API where its rendering and lifecycle contracts fit.
4. Keep Servo's event loop and WebView handles confined to one dedicated engine thread. Marshal UI input and callbacks across a serialized queue; never call thread-affine C API handles from arbitrary Swift threads.
5. Rendering must ultimately present frames through an iOS-native GPU path. The current C API exposes a software rendering-context constructor and screenshot callback; that is useful for an early bring-up experiment, not an acceptable final low-power/high-performance presentation path.
6. Media playback, audio-session coexistence, background/foreground transitions, memory pressure, and thermal adaptation are separate acceptance areas. Do not claim them complete until device-tested.

## Bring-up sequence

- [ ] Confirm the Servo C API can compile for `aarch64-apple-ios`.
- [ ] Resolve target-specific dependency/build failures without changing unrelated desktop or Android behavior.
- [ ] Implement an iOS rendering-context/presentation bridge; avoid per-frame full-screen RGBA copies in the final path.
- [ ] Add touch, keyboard, viewport, scale-factor, resize, and lifecycle forwarding.
- [ ] Build a minimal native browser shell around a real Servo WebView.
- [ ] Add tabs, bookmarks, history, downloads, and settings.
- [ ] Add media/audio coexistence and background behavior.
- [ ] Add memory/thermal profiling and regression tests on the target iPhone.
- [ ] Produce and verify an unsigned TrollStore `.tipa` artifact.

## Current feasibility notes

The upstream Servo README currently lists macOS, Linux, Windows, OpenHarmony, and Android as development platforms, not iOS. The repository has a C API crate, but its current C API rendering-context constructors expose software rendering only. The existing Android shell uses Android-specific JNI and platform dependencies; it is not an iOS app that can simply be renamed. iOS support therefore requires an explicit platform and rendering bring-up effort.

## Performance guardrails

- Do not run a permanent high-frequency polling timer while idle.
- Use Servo's event-loop waker and frame-ready callbacks to schedule work.
- Coalesce viewport updates and input events where semantics permit.
- Avoid copying full-resolution frames between Rust, Swift, and UIKit on every frame.
- Suspend nonessential browser work when backgrounded while preserving legitimate audio playback.
- Bound per-tab caches and release inactive tab resources under memory pressure.
- Measure CPU, GPU, memory, frame pacing, and thermal state on-device before tuning defaults.
