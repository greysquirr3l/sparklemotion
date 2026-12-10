//! `Window::paint_surface` with an IOSurface-backed `CVPixelBuffer`.
//!
//! GPUI's Metal renderer only accepts bi-planar 4:2:0 YCbCr full range
//! (`420f`) surfaces. A BGRA buffer is rejected at draw time with
//! "unsupported surface pixel format", so the CPU canvas has to be converted
//! to NV12 first. That conversion drops alpha and halves chroma resolution.
//!
//! On other platforms `Window::paint_surface` does not exist, and the layer
//! is absent.

#[cfg(target_os = "macos")]
pub(super) use apple::SurfaceLayer;

#[cfg(not(target_os = "macos"))]
pub(super) use portable::SurfaceLayer;

#[cfg(target_os = "macos")]
mod apple {
    use std::ptr::{self, NonNull};
    use std::slice;

    use gpui::{Bounds, Pixels, Window};
    use objc2_core_foundation::{CFDictionary, CFRetained, CFString, CFType};
    use objc2_core_video::{
        CVPixelBuffer, CVPixelBufferCreate, CVPixelBufferGetBaseAddressOfPlane,
        CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferGetHeightOfPlane,
        CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
        kCVPixelBufferIOSurfacePropertiesKey, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
        kCVReturnSuccess,
    };

    use super::super::error::SpikeError;
    use super::super::raster::{Canvas, SIDE};

    /// One reusable pixel buffer, rewritten in place every frame.
    #[derive(Debug)]
    pub(in super::super) struct SurfaceLayer {
        buffer: CFRetained<CVPixelBuffer>,
    }

    impl SurfaceLayer {
        pub(in super::super) fn new() -> Result<Self, SpikeError> {
            let empty: CFRetained<CFDictionary<CFString, CFType>> = CFDictionary::empty();
            // SAFETY: the key is a CoreVideo-owned constant with static lifetime.
            let key: &CFString = unsafe { kCVPixelBufferIOSurfacePropertiesKey };
            let value: &CFType = empty.as_ref();
            let attributes = CFDictionary::<CFString, CFType>::from_slices(&[key], &[value]);
            let mut raw: *mut CVPixelBuffer = ptr::null_mut();
            // SAFETY: `raw` is a valid out pointer. The attributes dictionary
            // maps a CFString key to a CFDictionary value as CoreVideo expects.
            let status = unsafe {
                CVPixelBufferCreate(
                    None,
                    SIDE as usize,
                    SIDE as usize,
                    kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
                    Some(attributes.as_opaque()),
                    NonNull::from(&mut raw),
                )
            };
            if status != kCVReturnSuccess {
                return Err(SpikeError(format!("CVPixelBufferCreate failed: {status}")));
            }
            let raw = NonNull::new(raw)
                .ok_or_else(|| SpikeError("CVPixelBufferCreate returned null".into()))?;
            // SAFETY: a successful create call transfers ownership of the buffer.
            let buffer = unsafe { CFRetained::from_raw(raw) };
            Ok(Self { buffer })
        }

        /// Converts the canvas to NV12 and writes it into the buffer.
        pub(in super::super) fn fill(&mut self, canvas: &Canvas) -> Result<(), SpikeError> {
            let flags = CVPixelBufferLockFlags::empty();
            // SAFETY: the buffer is alive and not locked elsewhere.
            let status = unsafe { CVPixelBufferLockBaseAddress(&self.buffer, flags) };
            if status != kCVReturnSuccess {
                return Err(SpikeError(format!("lock failed: {status}")));
            }
            let written = write_planes(&self.buffer, canvas.pixels());
            // SAFETY: balances the successful lock above.
            let status = unsafe { CVPixelBufferUnlockBaseAddress(&self.buffer, flags) };
            written?;
            if status != kCVReturnSuccess {
                return Err(SpikeError(format!("unlock failed: {status}")));
            }
            Ok(())
        }

        pub(in super::super) fn paint(&self, window: &mut Window, bounds: Bounds<Pixels>) {
            window.paint_surface(bounds, self.buffer.clone());
        }
    }

    #[expect(
        clippy::mut_from_ref,
        reason = "CoreVideo owns the pixels; the caller holds the base-address lock"
    )]
    fn plane_mut(buffer: &CVPixelBuffer, plane: usize) -> Option<(&mut [u8], usize)> {
        let base = CVPixelBufferGetBaseAddressOfPlane(buffer, plane);
        let stride = CVPixelBufferGetBytesPerRowOfPlane(buffer, plane);
        let rows = CVPixelBufferGetHeightOfPlane(buffer, plane);
        if base.is_null() {
            return None;
        }
        // SAFETY: the caller holds the base-address lock. CoreVideo reports a
        // plane of `stride * rows` bytes at `base`, and the two planes do not overlap.
        let bytes = unsafe { slice::from_raw_parts_mut(base.cast::<u8>(), stride * rows) };
        Some((bytes, stride))
    }

    fn write_planes(buffer: &CVPixelBuffer, pixels: &[[u8; 4]]) -> Result<(), SpikeError> {
        let (luma, luma_stride) = plane_mut(buffer, 0)
            .ok_or_else(|| SpikeError("luma plane has no base address".into()))?;
        let side = SIDE as usize;
        for (y, row) in luma.chunks_exact_mut(luma_stride).enumerate() {
            for (x, out) in row.iter_mut().take(side).enumerate() {
                let [b, g, r, _] = pixels.get(y * side + x).copied().unwrap_or_default();
                let (r, g, b) = (i32::from(r), i32::from(g), i32::from(b));
                *out = ((77 * r + 150 * g + 29 * b) >> 8).clamp(0, 255) as u8;
            }
        }
        let (chroma, chroma_stride) = plane_mut(buffer, 1)
            .ok_or_else(|| SpikeError("chroma plane has no base address".into()))?;
        for (cy, row) in chroma.chunks_exact_mut(chroma_stride).enumerate() {
            for (cx, pair) in row
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .take(side / 2)
                .enumerate()
            {
                let mut sum = [0_i32; 3];
                for (dy, dx) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                    let index = (cy * 2 + dy) * side + cx * 2 + dx;
                    let [b, g, r, _] = pixels.get(index).copied().unwrap_or_default();
                    sum[0] += i32::from(r);
                    sum[1] += i32::from(g);
                    sum[2] += i32::from(b);
                }
                let (r, g, b) = (sum[0] / 4, sum[1] / 4, sum[2] / 4);
                let cb = 128 + ((-43 * r - 85 * g + 128 * b) >> 8);
                let cr = 128 + ((128 * r - 107 * g - 21 * b) >> 8);
                *pair = [cb.clamp(0, 255) as u8, cr.clamp(0, 255) as u8];
            }
        }
        Ok(())
    }
}

#[cfg(not(target_os = "macos"))]
mod portable {
    use gpui::{Bounds, Pixels, Window};

    use super::super::error::SpikeError;
    use super::super::raster::Canvas;

    /// Placeholder: there is no surface path off macOS.
    #[derive(Debug)]
    pub(in super::super) struct SurfaceLayer;

    #[expect(
        clippy::unused_self,
        clippy::unnecessary_wraps,
        clippy::needless_pass_by_ref_mut,
        clippy::missing_const_for_fn,
        reason = "the placeholder keeps the signatures of the macOS layer the gallery calls"
    )]
    impl SurfaceLayer {
        pub(in super::super) fn new() -> Result<Self, SpikeError> {
            Err(SpikeError(
                "Window::paint_surface is macOS and iOS only".into(),
            ))
        }

        pub(in super::super) fn fill(&mut self, _canvas: &Canvas) -> Result<(), SpikeError> {
            Ok(())
        }

        pub(in super::super) fn paint(&self, _window: &mut Window, _bounds: Bounds<Pixels>) {}
    }
}
