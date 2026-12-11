/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::cell::Cell;
use std::ffi::{c_char, c_void, CString};
use std::rc::Rc;
use std::sync::Arc;

use servo_api::{DeviceIntRect, RgbaImage, SoftwareRenderingContext};
use surfman::Error;

use crate::refresh_driver::ServoRefreshDriver;

/// An opaque struct that abstracts a rendering context used
/// for managing an OpenGL or GLES rendering context.
///
/// See the documentation of the correpsonding [servo::RenderingContext]
/// trait in the Rust API for more details.
/// [servo::RenderingContext]: https://doc.servo.org/servo/trait.RenderingContext.html
///
/// Handles to this object can be created using one of the
/// [`servo_rendering_context_create_*`] functions.
///
/// # Thread safety
/// The handle must be used only from the thread that created it.
// cbindgen:opaque
pub struct RenderingContext {
    pub(crate) inner: Rc<dyn servo_api::RenderingContext>,
}


/// Callbacks supplied by an embedder that owns an existing OpenGL ES 3 context.
///
/// The callbacks run on the Servo rendering thread. prepare_for_rendering must bind
/// the framebuffer Servo should draw into; present must submit the layer/renderbuffer.
/// The embedder must keep user_data and every callback target alive until destroy.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ServoExternalRenderingContextCallbacks {
    pub make_current: extern "C" fn(user_data: *mut c_void) -> bool,
    pub prepare_for_rendering: extern "C" fn(user_data: *mut c_void),
    pub resize: extern "C" fn(user_data: *mut c_void, width: u32, height: u32),
    pub present: extern "C" fn(user_data: *mut c_void),
    pub get_proc_address: extern "C" fn(
        user_data: *mut c_void,
        symbol: *const c_char,
    ) -> *const c_void,
    pub destroy: extern "C" fn(user_data: *mut c_void),
}

struct ExternalGlesRenderingContext {
    size: Cell<dpi::PhysicalSize<u32>>,
    user_data: *mut c_void,
    callbacks: ServoExternalRenderingContextCallbacks,
    gleam_gl: Rc<dyn gleam::gl::Gl>,
    glow_gl: Arc<glow::Context>,
}

impl Drop for ExternalGlesRenderingContext {
    fn drop(&mut self) {
        (self.callbacks.destroy)(self.user_data);
    }
}

impl servo_api::RenderingContext for ExternalGlesRenderingContext {
    fn prepare_for_rendering(&self) {
        (self.callbacks.prepare_for_rendering)(self.user_data);
    }

    fn read_to_image(&self, _source_rectangle: DeviceIntRect) -> Option<RgbaImage> {
        // Avoid a full-frame GPU readback on the native presentation path.
        None
    }

    fn size(&self) -> dpi::PhysicalSize<u32> {
        self.size.get()
    }

    fn resize(&self, size: dpi::PhysicalSize<u32>) {
        if size.width == 0 || size.height == 0 || self.size.get() == size {
            return;
        }
        (self.callbacks.resize)(self.user_data, size.width, size.height);
        self.size.set(size);
    }

    fn present(&self) {
        (self.callbacks.present)(self.user_data);
    }

    fn make_current(&self) -> Result<(), Error> {
        if (self.callbacks.make_current)(self.user_data) {
            Ok(())
        } else {
            Err(Error::Failed)
        }
    }

    fn gleam_gl_api(&self) -> Rc<dyn gleam::gl::Gl> {
        self.gleam_gl.clone()
    }

    fn glow_gl_api(&self) -> Arc<glow::Context> {
        self.glow_gl.clone()
    }
}

/// Creates a rendering context around an OpenGL ES context owned by the embedder.
/// Intended for native iOS EAGL/CAEAGLLayer integration. This path does not create
/// a Surfman window, EGL display, software framebuffer, or full-frame pixel copy.
///
/// Returns NULL if the embedder cannot make its context current. On success, the
/// returned handle owns the callback resource and invokes destroy exactly once
/// when the rendering context is freed or consumed by a WebView builder.
///
/// # Safety
///
/// The caller must ensure callbacks contains valid function pointers, user_data
/// remains valid until destroy is called, and callbacks do not unwind across C ABI.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn servo_rendering_context_create_external_gles(
    width: u32,
    height: u32,
    user_data: *mut c_void,
    callbacks: ServoExternalRenderingContextCallbacks,
) -> *mut RenderingContext {
    if width == 0 || height == 0 || !(callbacks.make_current)(user_data) {
        return std::ptr::null_mut();
    }

    let load_symbol = |name: &str| {
        let Ok(symbol) = CString::new(name) else {
            return std::ptr::null();
        };
        (callbacks.get_proc_address)(user_data, symbol.as_ptr())
    };

    // SAFETY: The embedder made its GLES context current above and promises that
    // get_proc_address returns valid GLES function pointers for the context lifetime.
    let gleam_gl = unsafe { gleam::gl::GlesFns::load_with(load_symbol) };
    // SAFETY: The same current-context and function-pointer guarantees apply here.
    let glow_gl = unsafe { glow::Context::from_loader_function(load_symbol) };

    Box::into_raw(Box::new(RenderingContext {
        inner: Rc::new(ExternalGlesRenderingContext {
            size: Cell::new(dpi::PhysicalSize::new(width, height)),
            user_data,
            callbacks,
            gleam_gl,
            glow_gl: Arc::new(glow_gl),
        }),
    }))
}

/// Creates a new software rendering context for headless rendering.
///
/// Returns a newly allocated `RenderingContext` handle, or `NULL` on
/// failure.
/// The ownership of the returned handle is transferred to the caller,
/// who must free it with [`servo_rendering_context_free`] or consume it
/// by passing it to `servo_webview_builder_create`.
#[unsafe(no_mangle)]
pub extern "C" fn servo_rendering_context_create_software(
    width: u32,
    height: u32,
) -> *mut RenderingContext {
    let size = dpi::PhysicalSize::new(width, height);
    match SoftwareRenderingContext::new(size) {
        Ok(context) => Box::into_raw(Box::new(RenderingContext {
            inner: Rc::new(context),
        })),
        Err(error) => {
            log::error!("Failed to create SoftwareRenderingContext: {error:?}");
            std::ptr::null_mut()
        },
    }
}

/// Creates a new software rendering context for headless rendering, whose
/// frames are started by `refresh_driver` instead of Servo's own timer.
///
/// Returns a newly allocated `RenderingContext` handle, or `NULL` on
/// failure.
/// The ownership of the returned handle is transferred to the caller,
/// who must free it with [`servo_rendering_context_free`] or consume it
/// by passing it to `servo_webview_builder_create`.
/// The ownership of `refresh_driver` remains with the caller after the call.
///
/// # Safety
///
/// The caller must ensure that:
///
/// - `refresh_driver` was previously returned by `servo_refresh_driver_create`
///   and has not yet been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn servo_rendering_context_create_software_with_refresh_driver(
    width: u32,
    height: u32,
    refresh_driver: *mut ServoRefreshDriver,
) -> *mut RenderingContext {
    assert!(
        !refresh_driver.is_null(),
        "refresh_driver pointer must not be null"
    );

    // SAFETY: The caller is assumed to uphold the safety requirements
    // for `refresh_driver` documented above.
    let refresh_driver = unsafe { &*refresh_driver };

    let size = dpi::PhysicalSize::new(width, height);
    match SoftwareRenderingContext::new_with_refresh_driver(size, refresh_driver.inner.clone()) {
        Ok(context) => Box::into_raw(Box::new(RenderingContext {
            inner: Rc::new(context),
        })),
        Err(error) => {
            log::error!("Failed to create SoftwareRenderingContext: {error:?}");
            std::ptr::null_mut()
        },
    }
}

/// Destroys `context` and frees its memory.
///
/// `context` is a handle to a `RenderingContext` object.
/// The ownership of `context` is transferred to the function. The caller
/// must not use or free `context` again.
///
/// # Safety
///
/// The caller must ensure that:
///
/// - `context` was previously returned by one of the
///   `servo_rendering_context_create_*` functions and has not yet been
///   freed nor passed to another API that takes ownership of it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn servo_rendering_context_free(context: *mut RenderingContext) {
    assert!(!context.is_null(), "context pointer must not be null");

    // SAFETY: The caller is assumed to uphold the safety requirements
    // for `context` documented above.
    unsafe {
        let _ = Box::from_raw(context);
    }
}
