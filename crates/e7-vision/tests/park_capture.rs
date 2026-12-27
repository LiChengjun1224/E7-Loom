//! 只操作测试自建的离屏窗口。手动在有桌面合成器的 Windows 会话运行。
#![cfg(windows)]
use e7_vision::{park::ParkedWindow, screen_share::ScreenShareCapture};
use std::ptr::null_mut;
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::*,
};
struct Window(HWND);
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.0);
        }
    }
}
impl Window {
    fn position(&self) -> (i32, i32) {
        unsafe {
            let mut r = RECT::default();
            assert_ne!(GetWindowRect(self.0, &mut r), 0);
            (r.left, r.top)
        }
    }
}
#[test]
#[ignore = "需要已登录的 Windows DWM 会话"]
fn background_preview_tracks_pixels_and_restores_position() {
    let _ = e7_vision::windows::enable_per_monitor_dpi();
    let win = unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN) + GetSystemMetrics(SM_CXVIRTUALSCREEN) + 10;
        let hwnd = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            windows_sys::core::w!("STATIC"),
            windows_sys::core::w!("Offscreen Capture Test"),
            WS_POPUP,
            x,
            40,
            640,
            360,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
        );
        assert!(!hwnd.is_null());
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        UpdateWindow(hwnd);
        Window(hwnd)
    };
    use windows::Win32::Graphics::{
        Direct3D::D3D_DRIVER_TYPE_HARDWARE,
        Direct3D11::*,
        Dxgi::{Common::*, *},
    };
    let desc = DXGI_SWAP_CHAIN_DESC {
        BufferDesc: DXGI_MODE_DESC {
            Width: 640,
            Height: 360,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            ..Default::default()
        },
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 2,
        OutputWindow: windows::Win32::Foundation::HWND(win.0),
        Windowed: true.into(),
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
        ..Default::default()
    };
    let (mut swap, mut device, mut context) = (None, None, None);
    unsafe {
        D3D11CreateDeviceAndSwapChain(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            windows::Win32::Foundation::HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&desc),
            Some(&mut swap),
            Some(&mut device),
            None,
            Some(&mut context),
        )
        .unwrap();
    }
    let swap = swap.unwrap();
    let context = context.unwrap();
    let mut target = None;
    unsafe {
        let tex: ID3D11Texture2D = swap.GetBuffer(0).unwrap();
        device
            .unwrap()
            .CreateRenderTargetView(&tex, None, Some(&mut target))
            .unwrap();
    }
    let target = target.unwrap();
    let original = win.position();
    let mut guard = ParkedWindow::park(win.0 as isize).unwrap();
    assert_ne!(win.position(), original);
    assert!(ParkedWindow::park(win.0 as isize).is_err());
    let mut capture = ScreenShareCapture::new(win.0 as u64);
    let mut last = None;
    for (expected, size) in [
        ([255, 0, 0], (640, 360)),
        ([0, 255, 0], (320, 180)),
        ([0, 0, 255], (640, 360)),
    ] {
        let mut seen = false;
        for _ in 0..8 {
            unsafe {
                let mut message = MSG::default();
                while PeekMessageW(&mut message, win.0, 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&message);
                }
            }
            unsafe {
                context.ClearRenderTargetView(
                    &target,
                    &[
                        expected[0] as f32 / 255.,
                        expected[1] as f32 / 255.,
                        expected[2] as f32 / 255.,
                        1.,
                    ],
                );
                swap.Present(0, DXGI_PRESENT(0)).ok().unwrap();
            }
            std::thread::sleep(std::time::Duration::from_millis(35));
            let previous = last.as_ref().map(|image: &image::RgbImage| image.as_ptr());
            let frame = if size.0 == 640 {
                capture.grab_reusing(&mut last)
            } else {
                capture.preview(size)
            };
            match frame {
                Ok(image) => {
                    assert_eq!(image.dimensions(), size);
                    if size.0 == 640
                        && let Some(ptr) = previous
                    {
                        assert_eq!(image.as_ptr(), ptr);
                    }
                    let got = image.get_pixel(120, 90).0;
                    if size.0 == 640 {
                        last = Some(image);
                    }
                    if got.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 3) {
                        seen = true;
                        break;
                    }
                }
                Err(err) => eprintln!("{}", err.message()),
            }
        }
        assert!(seen, "未映射到预期像素 {expected:?}");
    }
    drop(capture);
    guard.restore().unwrap();
    guard.restore().unwrap();
    assert_eq!(win.position(), original);
    drop(ParkedWindow::park(win.0 as isize).unwrap());
    assert_eq!(win.position(), original);
}
