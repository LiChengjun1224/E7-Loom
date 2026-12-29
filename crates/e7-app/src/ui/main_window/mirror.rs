//! 由 DWM 持续合成客户区。控件只负责绑定窗口和同步布局，不传送像素。
use super::Message;
use iced::advanced::{
    Clipboard, Layout, Shell, Widget, layout, mouse, renderer,
    widget::{Tree, tree},
};
use iced::{Event, Length, Rectangle, Renderer, Size, Theme, window};
use windows_sys::Win32::{
    Foundation::RECT, Graphics::Dwm::*, UI::WindowsAndMessaging::GetClientRect,
};

pub(super) struct Mirror {
    pub destination: usize,
    pub source: u64,
}

#[derive(Default)]
struct Binding {
    thumbnail: isize,
    source: u64,
    destination: usize,
    rect: Option<[i32; 4]>,
}

impl Drop for Binding {
    fn drop(&mut self) {
        if self.thumbnail != 0 {
            unsafe {
                DwmUnregisterThumbnail(self.thumbnail);
            }
        }
    }
}

fn fit(bounds: Rectangle, scale: f32, width: i32, height: i32) -> [i32; 4] {
    let ratio = (bounds.width / width as f32).min(bounds.height / height as f32);
    let w = width as f32 * ratio;
    let h = height as f32 * ratio;
    let x = bounds.x + (bounds.width - w) * 0.5;
    let y = bounds.y + (bounds.height - h) * 0.5;
    [x, y, x + w, y + h].map(|v| (v * scale).round() as i32)
}

impl Binding {
    fn sync(&mut self, target: &Mirror, bounds: Rectangle) -> Result<(), i32> {
        if self.source != target.source || self.destination != target.destination {
            *self = Self {
                source: target.source,
                destination: target.destination,
                ..Self::default()
            };
        }
        let mut client = RECT::default();
        if unsafe { GetClientRect(self.source as _, &mut client) } == 0 {
            return Err(-1);
        }
        if client.right <= 0 || client.bottom <= 0 || bounds.width <= 0. || bounds.height <= 0. {
            return Ok(());
        }
        let scale = e7_vision::windows::window_dpi(self.destination as u64) as f32 / 96.;
        let rect = fit(bounds, scale, client.right, client.bottom);
        if self.rect == Some(rect) {
            return Ok(());
        }
        if self.thumbnail == 0 {
            let hr = unsafe {
                DwmRegisterThumbnail(self.destination as _, self.source as _, &mut self.thumbnail)
            };
            if hr < 0 {
                return Err(hr);
            }
        }
        let [left, top, right, bottom] = rect;
        let properties = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_VISIBLE | DWM_TNP_RECTDESTINATION | DWM_TNP_SOURCECLIENTAREAONLY,
            rcDestination: RECT {
                left,
                top,
                right,
                bottom,
            },
            fVisible: 1,
            fSourceClientAreaOnly: 1,
            ..Default::default()
        };
        let hr = unsafe { DwmUpdateThumbnailProperties(self.thumbnail, &properties) };
        if hr < 0 {
            return Err(hr);
        }
        self.rect = Some(rect);
        Ok(())
    }
}

impl Widget<Message, Theme, Renderer> for Mirror {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Binding>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(Binding::default())
    }
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }
    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, Length::Fill, Length::Fill)
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        if matches!(event, Event::Window(window::Event::RedrawRequested(_)))
            && let Err(hr) = tree
                .state
                .downcast_mut::<Binding>()
                .sync(self, layout.bounds())
        {
            shell.publish(Message::MirrorFailed(self.source, hr));
        }
    }
    fn draw(
        &self,
        _: &Tree,
        _: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        _: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fits_client_at_high_dpi() {
        let bounds = Rectangle {
            x: 100.,
            y: 80.,
            width: 400.,
            height: 240.,
        };
        assert_eq!(fit(bounds, 2., 1961, 1103), [200, 175, 1000, 625]);
        assert_eq!(fit(bounds, 1.5, 900, 1200), [315, 120, 585, 480]);
    }

    #[test]
    #[ignore = "需要正在运行的游戏窗口"]
    fn bind_real_client_offscreen() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WS_POPUP,
        };
        let source = std::env::var("E7_MIRROR_HWND").unwrap().parse().unwrap();
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                std::ptr::null(),
                WS_POPUP,
                -10000,
                -10000,
                1200,
                900,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        assert!(!hwnd.is_null());
        let target = Mirror {
            destination: hwnd as usize,
            source,
        };
        let mut binding = Binding::default();
        let mut rect = Rectangle {
            x: 10.,
            y: 10.,
            width: 400.,
            height: 240.,
        };
        binding.sync(&target, rect).unwrap();
        let id = binding.thumbnail;
        assert_ne!(id, 0);
        rect.width = 450.;
        binding.sync(&target, rect).unwrap();
        assert_eq!(id, binding.thumbnail);
        drop(binding);
        unsafe {
            DestroyWindow(hwnd);
        }
    }
}
