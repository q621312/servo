# iOS Rendering Bridge — Engineering Notes

## Current C API rendering surface

The current `ffi/capi/rendering_context.rs` exports only software rendering-context constructors:

- `servo_rendering_context_create_software(width, height)`
- `servo_rendering_context_create_software_with_refresh_driver(...)`

The software path exposes pixels through readback and is useful for diagnostics or a temporary bring-up only. It is not acceptable as the normal iPhone frame-presentation path because it requires CPU-visible frame transfer.

Servo's `RenderingContext` trait is a Rust-level OpenGL/GLES contract. Swift cannot implement a Rust trait object through the C ABI; an iOS implementation must live on the Rust side or behind a dedicated native adapter with opaque C handles.

## Verified iOS build blocker: Surfman has no iOS backend

The first iOS ARM64 CI attempt reached Cargo dependency compilation and failed inside `surfman 0.14.0`, before compiling the Servo C API changes:

```
error[E0433]: cannot find module or crate `default` in this scope
  --> surfman-0.14.0/src/lib.rs:63-66
pub use default::connection::Connection;
pub use default::context::{Context, ContextDescriptor};
pub use default::device::{Adapter, Device};
pub use default::surface::{NativeWidget, Surface, SurfaceTexture};
```

The failure is not caused by the new C touch API. The current Surfman 0.14.0 platform list documents Windows, macOS, Linux/Unix and Android backends, but not iOS. Servo's paint crate also requests Surfman's `sm-x11` feature unconditionally; that feature is not an iOS backend and must not be mistaken for one.

Consequences:

- Changing only the GitHub Actions runner, Rust toolchain, or iOS target installation cannot fix this.
- Removing `sm-x11` alone is insufficient: Surfman still needs a platform-selected `default` implementation for iOS.
- Do not mask this by skipping Surfman, forcing a software bitmap loop, or marking the cross-compile check as successful.
- The current iOS ARM64 build is **blocked** until a real Surfman iOS backend (or a deliberate Servo rendering abstraction that avoids Surfman on iOS) is implemented.

## Required backend investigation and implementation

Before changing Cargo features, map the complete Surfman usage in Servo's paint/WebRender integration and identify the minimum backend contract required by the pinned Servo revision. Then choose and implement one supported design:

1. **Surfman iOS backend:** fork/vendor the pinned Surfman version and add target-gated iOS modules for connection, device, context and surface lifecycle. Integrate with UIKit-owned presentation surfaces and a supported Apple graphics API. Keep all platform objects and rendering calls on the owning render thread.
2. **Renderer abstraction split:** if the current Servo paint/WebRender stack can support it without breaking WebGL/WebXR, isolate Surfman behind a platform abstraction and provide an iOS implementation. This must be a real renderer integration, not a compile-only stub.

The backend must define context creation/currentness, surface creation and resize, presentation, GL API access required by the pinned renderer, resource sharing/lifetime, and teardown. Confirm whether the existing WebRender path requires GLES/OpenGL semantics or can use a Metal implementation before selecting the API. Do not assume that an EAGL/CAEAGLLayer adapter can be dropped into Surfman 0.14.0: iOS support is not present in the current dependency.

## Proposed app/thread boundary

- UIKit owns the view and its lifecycle.
- A dedicated Servo/render thread owns all Servo handles and the rendering context. Calls touching `Servo`, `WebView`, or rendering state are serialized on this thread.
- Swift forwards viewport size, scale factor, navigation, and touch/pointer input to the engine thread. It must not access thread-affine Servo handles from the UIKit main thread.
- Frame-ready notifications wake the presentation path; do not run a permanent high-frequency timer while idle.
- Expose only opaque handles and C-compatible values over the ABI. Never expose Rust trait objects or Rust-owned references to Swift.

## Required C API work

- Add a Rust-owned iOS rendering-context constructor only after the backend contract is implemented.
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
