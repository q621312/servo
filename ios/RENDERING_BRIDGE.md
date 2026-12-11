# iOS Rendering Bridge — Engineering Notes

## What the current C API can and cannot do

The current `ffi/capi/rendering_context.rs` exports only:

- `servo_rendering_context_create_software(width, height)`
- `servo_rendering_context_create_software_with_refresh_driver(...)`

Both construct Servo's `SoftwareRenderingContext`. Servo documents this implementation as software OpenGL and generally slow. It exposes pixels through `read_to_image`, so using the current C API as-is would require a readback/copy path and is not the final iPhone rendering solution.

Servo's public `RenderingContext` trait is a lower-level OpenGL/GLES contract. It includes preparation, readback, size/resize, presentation, making the context current, and both gleam/glow GL API accessors. A custom implementation is possible at the Rust API level, but Swift cannot implement this Rust trait directly across the C ABI.

## Proposed first hardware-accelerated bring-up

The first milestone should be an iOS-native OpenGL ES presentation surface, not a CPU bitmap loop:

1. UIKit owns a `CAEAGLLayer`-backed view and its lifecycle.
2. A dedicated Servo/render thread owns the GL context and every Servo handle. All calls that touch `Servo`, `WebView`, or the rendering context are serialized on this thread, matching the C API's thread-affinity contract.
3. The iOS adapter creates/binds a drawable surface and framebuffer, implements Servo's `RenderingContext` contract, and presents only on Servo's frame-ready notification.
4. Swift sends viewport size, scale factor, navigation, and input events to the engine thread. It must not call thread-affine Servo handles from the UIKit main thread.
5. The app requests a redraw when Servo signals a new frame; it does not run a permanent high-frequency timer while idle.

This is a proposed porting path, not a claim that Surfman already has a working iOS backend. The exact integration point must be verified against the pinned Surfman version and iOS SDK during the next implementation pass. OpenGL ES is deprecated by Apple, so this is a compatibility-first bring-up route; a later Metal/WebRender backend can be evaluated separately if the existing renderer abstraction cannot meet performance goals.

## Required C API work

- Add a Rust-owned iOS rendering-context constructor behind `cfg(target_os = "ios")` (or a dedicated iOS bridge crate) and expose only opaque handles over C.
- Do not expose Rust trait objects or Rust-owned references to Swift.
- Add C ABI touch/pointer forwarding that maps UIKit touch phases and coordinates into Servo input events. Mouse-only emulation is not sufficient for mobile web interaction.
- Add explicit context resize, scale, visibility, suspend/resume, and teardown functions.
- Add a frame-ready callback and a wake callback that are safe to signal from Servo worker threads; dispatch actual GL work to the context-owning thread.
- Keep readback/screenshot APIs for diagnostics only. They must not be the normal frame presentation path.

## Acceptance checks

- A real iOS ARM64 build links the adapter and Servo C API.
- A test page with scrolling, pinch zoom, forms, canvas/WebGL, and video can render on-device.
- No full-viewport RGBA readback/copy occurs for ordinary frames.
- Context creation, resize, app backgrounding, memory pressure, and teardown do not deadlock or access a stale UIKit object.
- CPU/GPU/frame-time and thermal measurements are collected on the iPhone 12 mini before enabling aggressive defaults.
