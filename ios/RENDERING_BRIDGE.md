# iOS Rendering Bridge — Engineering Notes

## Current Servo rendering surface

The current `ffi/capi/rendering_context.rs` exports only software rendering-context constructors:

- `servo_rendering_context_create_software(width, height)`
- `servo_rendering_context_create_software_with_refresh_driver(...)`

The software path exposes pixels through readback and is useful for diagnostics or a temporary bring-up only. It is not acceptable as the normal iPhone frame-presentation path because it requires CPU-visible frame transfer.

Servo's `RenderingContext` trait is a Rust-level OpenGL/GLES contract. Swift cannot implement a Rust trait object through the C ABI; an iOS implementation must live on the Rust side or behind a dedicated native adapter with opaque C handles.

## Verified iOS build blocker: Surfman 0.14.0 has no selected iOS backend

The iOS ARM64 workflow reaches Cargo dependency compilation and fails inside `surfman 0.14.0`, before compiling the Servo C API changes:

```
error[E0433]: cannot find module or crate `default` in this scope
  --> surfman-0.14.0/src/lib.rs:63-66
pub use default::connection::Connection;
pub use default::context::{Context, ContextDescriptor};
pub use default::device::{Adapter, Device};
pub use default::surface::{NativeWidget, Surface, SurfaceTexture};
```

Source inspection of the exact `v0.14.0` tag identifies why:

- `build.rs` declares an `ios_platform` cfg alias, but no backend module or `default` re-export uses it.
- `src/lib.rs` compiles `cgl` only for macOS.
- `src/lib.rs` compiles `hardware_buffer` only for Android and OpenHarmony.
- The Unix X11/Wayland path is gated by `free_unix`, which explicitly excludes Apple platforms. iOS therefore gets neither the Unix backend nor its `default` re-export.
- The EGL bindings generated for Unix targets do not create an EGL backend. iOS does not gain a native EGL display/context by being classified as Unix.
- Servo's `components/shared/paint/Cargo.toml` requests Surfman's `sm-x11` feature, but `sm-x11` cannot select an X11 backend on iOS because the `free_unix` condition is false.

The failure is not caused by the new C touch API. Changing the Runner, Rust toolchain, or target installation cannot fix this. Removing `sm-x11` alone is also insufficient: Surfman still has no iOS `default` backend. Do not mask the failure with a no-op module, skip Surfman, or route ordinary frames through a full-screen software bitmap copy.

## Backend decision: implement a real iOS GLES backend first

The current Servo/Surfman integration consumes OpenGL/GLES through `glow` and Surfman's `Device`/surface interfaces. A Metal-only implementation cannot be substituted into that interface: Metal requires a coordinated WebRender/Servo renderer change, not just a Surfman platform module.

For the first native iOS bring-up, implement a target-gated EAGL backend in the pinned Surfman fork:

- Add `src/ios/` with `connection.rs`, `context.rs`, `device.rs`, `surface.rs`, and `mod.rs`.
- Select it under `cfg(target_os = "ios")` and re-export its types as Surfman's `default` backend.
- Use EAGL/OpenGL ES 3 where available; report `GLApi::GLES`.
- Wrap the app-owned `CAEAGLLayer` as the widget surface. Allocate/bind framebuffer and color renderbuffer storage with the EAGL drawable API, and present through the EAGL context's renderbuffer presentation call.
- Implement generic GPU-only offscreen surfaces and texture sharing with an EAGL sharegroup. Use `GL_TEXTURE_2D`; do not reuse macOS IOSurface/CGL texture-rectangle assumptions.
- Keep context creation, currentness, surface mutation, presentation, and destruction on the owning render thread. UIKit view/layer lifetime must be retained and released on the correct thread.
- Add iOS-targeted dependencies/framework links only under `cfg(target_os = "ios")`. Do not enable AppKit or macOS CGL dependencies for iOS.

EAGL is deprecated by Apple. This is a compatibility bridge for the requested iOS 15/16-era device target, not the long-term renderer choice. Keep the backend boundary narrow so a future Metal/WebRender port can replace it. Before implementing, verify the exact EAGL availability and deployment-target behavior in the selected Xcode SDK; never claim the backend is complete based on a compile-only stub.

## Backend contract that must be covered

The implementation must satisfy every required method in Surfman 0.14.0's `Connection` and `Device` traits, not merely create an EAGL context. In particular:

1. Connection creation, GL API reporting, adapter/device creation, and native-widget wrapping.
2. Context descriptor creation, context/sharegroup creation, current/no-current transitions, proc-address lookup, and explicit destruction.
3. Widget and generic surface creation, framebuffer metadata, resize, bind/unbind, presentation, texture wrapping, and explicit destruction.
4. Correct ownership/thread-affinity for UIKit layer objects, EAGL contexts, renderbuffers, framebuffers, and shared textures.
5. Error propagation instead of panics for expected platform failures.

The first implementation should deliberately return a documented unsupported error for any surface-sharing mode that cannot yet be implemented safely; it must not silently claim support. Servo/WebRender requirements for those modes must be checked before that restriction is accepted.

## Proposed app/thread boundary

- UIKit owns the view and its lifecycle.
- A dedicated Servo/render thread owns all Servo handles and the rendering context. Calls touching `Servo`, `WebView`, or rendering state are serialized on this thread.
- Swift forwards viewport size, scale factor, navigation, and touch/pointer input to the engine thread. It must not access thread-affine Servo handles from the UIKit main thread.
- Frame-ready notifications wake the presentation path; do not run a permanent high-frequency timer while idle.
- Expose only opaque handles and C-compatible values over the ABI. Never expose Rust trait objects or Rust-owned references to Swift.

## Required C API work after the backend exists

- Add a Rust-owned iOS rendering-context constructor.
- Add C ABI touch/pointer forwarding for UIKit touch phases, stable pointer IDs, coordinates, and cancellation.
- Add explicit context resize, scale, visibility, suspend/resume, and teardown functions.
- Add frame-ready and wake callbacks safe to signal from Servo worker threads; actual rendering work must execute on the context-owning thread.
- Keep readback/screenshot APIs for diagnostics only, never ordinary frame presentation.

## Acceptance checks

- A real iOS ARM64 build compiles and links the backend and Servo C API.
- A test page with scrolling, pinch zoom, forms, canvas/WebGL, and video renders on-device.
- No full-viewport RGBA readback/copy occurs for ordinary frames.
- Context creation, resize, app backgrounding, memory pressure, and teardown do not deadlock or access stale UIKit objects.
- CPU/GPU/frame-time and thermal measurements are collected on iPhone 12 mini before enabling aggressive defaults.
