//! 后台收起普通顶层窗口。调用方可显式 restore 获取错误，Drop 负责兜底。

#[cfg(windows)]
pub use platform::ParkedWindow;

#[cfg(not(windows))]
pub struct ParkedWindow(());

#[cfg(not(windows))]
impl ParkedWindow {
    pub fn park(_handle: isize) -> Result<Self, String> {
        Err("后台收起窗口仅支持 Windows".into())
    }

    pub fn restore(&mut self) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(windows)]
mod platform {
    use std::sync::Mutex;
    use windows_sys::Win32::{
        Foundation::{HWND, RECT},
        Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
        },
        UI::WindowsAndMessaging::{
            GA_ROOT, GetAncestor, GetPropW, GetSystemMetrics, GetWindowRect,
            GetWindowThreadProcessId, IsIconic, IsWindowVisible, IsZoomed, RemovePropW,
            SM_CXVIRTUALSCREEN, SM_XVIRTUALSCREEN, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOSIZE,
            SWP_NOZORDER, SetPropW, SetWindowPos,
        },
    };

    const KEY: *const u16 = windows_sys::w!("E7Vision.ParkedWindow.v1");
    // 串行化本进程内的检查和标记，不跨 SetWindowPos 持锁。
    static NEXT_TOKEN: Mutex<usize> = Mutex::new(1);

    #[must_use = "丢弃守卫会立即还原窗口"]
    pub struct ParkedWindow {
        handle: isize,
        owner: (u32, u32),
        original: RECT,
        placement: windows_sys::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT,
        token: usize,
    }

    fn owner(hwnd: HWND) -> Result<(u32, u32), String> {
        let mut pid = 0;
        let tid = unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if tid == 0 || pid == 0 {
            return Err("窗口已关闭或句柄无效".into());
        }
        Ok((pid, tid))
    }

    fn normal_rect(hwnd: HWND) -> Result<RECT, String> {
        unsafe {
            if GetAncestor(hwnd, GA_ROOT) != hwnd || IsWindowVisible(hwnd) == 0 {
                return Err("仅支持可见的顶层窗口".into());
            }
            if IsIconic(hwnd) != 0 || IsZoomed(hwnd) != 0 {
                return Err("无法安全移动最小化或最大化窗口，请先还原为普通窗口".into());
            }
            let mut rect = RECT::default();
            if GetWindowRect(hwnd, &mut rect) == 0
                || rect.left >= rect.right
                || rect.top >= rect.bottom
            {
                return Err("无法获取有效窗口位置".into());
            }
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) == 0 {
                return Err("无法判断窗口是否全屏".into());
            }
            let screen = info.rcMonitor;
            if rect.left <= screen.left
                && rect.top <= screen.top
                && rect.right >= screen.right
                && rect.bottom >= screen.bottom
            {
                return Err("窗口覆盖整个显示器，无法安全移动，请退出全屏并切换为普通窗口".into());
            }
            Ok(rect)
        }
    }

    impl ParkedWindow {
        pub fn park(handle: isize) -> Result<Self, String> {
            let hwnd = handle as HWND;
            let identity = owner(hwnd)?;
            let original = normal_rect(hwnd)?;
            let mut placement =
                windows_sys::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT::default();
            placement.length = std::mem::size_of_val(&placement) as u32;
            if unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::GetWindowPlacement(
                    hwnd,
                    &mut placement,
                )
            } == 0
            {
                return Err("无法保存游戏窗口位置".into());
            }
            let left = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
            let width = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
            if width <= 0 {
                return Err("无法获取虚拟屏幕宽度".into());
            }
            // 选较近的左右边缘，保留一像素，尽量避免跨屏 DPI 变化。
            let right = left + width;
            let x = if original.left - left < right - original.right {
                left + 1 - (original.right - original.left)
            } else {
                right - 1
            };
            let token = {
                let mut next = NEXT_TOKEN.lock().unwrap_or_else(|e| e.into_inner());
                if owner(hwnd)? != identity {
                    return Err("收起前窗口身份已变化".into());
                }
                if !unsafe { GetPropW(hwnd, KEY) }.is_null() {
                    return Err("窗口已由其他守卫收起".into());
                }
                let token = *next;
                *next = next.wrapping_add(1).max(1);
                if unsafe { SetPropW(hwnd, KEY, token as _) } == 0 {
                    return Err(format!(
                        "无法标记窗口身份，收起已取消：{}",
                        std::io::Error::last_os_error()
                    ));
                }
                token
            };
            let mut guard = Self {
                handle,
                owner: identity,
                original,
                placement,
                token,
            };
            if let Err(error) = guard.move_to(x, original.top) {
                return match guard.restore() {
                    Ok(()) => Err(format!("收起失败，已还原：{error}")),
                    Err(rollback) => Err(format!("收起失败：{error}；还原失败：{rollback}")),
                };
            }
            Ok(guard)
        }

        // HWND 即使在同一个线程内也可能复用，窗口销毁时其属性随之失效。
        fn checked_hwnd(&self) -> Result<HWND, String> {
            let hwnd = self.handle as HWND;
            if owner(hwnd)? != self.owner || unsafe { GetPropW(hwnd, KEY) } as usize != self.token {
                return Err("窗口身份已变化，停止移动以防句柄复用".into());
            }
            Ok(hwnd)
        }

        fn move_to(&self, x: i32, y: i32) -> Result<(), String> {
            let before = normal_rect(self.checked_hwnd()?)?;
            let hwnd = self.checked_hwnd()?;
            if before.left != x || before.top != y {
                let flags = SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER;
                if unsafe { SetWindowPos(hwnd, std::ptr::null_mut(), x, y, 0, 0, flags) } == 0 {
                    return Err(format!("移动窗口失败：{}", std::io::Error::last_os_error()));
                }
            }
            let actual = normal_rect(self.checked_hwnd()?)?;
            let old = self.original;
            if actual.left != x
                || actual.top != y
                || actual.right - actual.left != old.right - old.left
                || actual.bottom - actual.top != old.bottom - old.top
            {
                return Err(format!(
                    "窗口位置或尺寸校验失败，预期左上角 ({x}, {y})，实际边界 ({}, {}, {}, {})",
                    actual.left, actual.top, actual.right, actual.bottom
                ));
            }
            Ok(())
        }

        fn unmark(&mut self) -> Result<(), String> {
            let hwnd = self.checked_hwnd()?;
            if unsafe { RemovePropW(hwnd, KEY) } as usize != self.token {
                return Err("无法清除窗口身份标记".into());
            }
            self.token = 0;
            Ok(())
        }

        /// 成功后重复调用无副作用，失败时保留守卫供重试。
        pub fn restore(&mut self) -> Result<(), String> {
            if self.token == 0 {
                return Ok(());
            }
            let hwnd = self.checked_hwnd()?;
            if unsafe { IsIconic(hwnd) != 0 || IsZoomed(hwnd) != 0 } {
                // 用户后来手动最小化或最大化，仅修复常规窗口的位置，不主动抢焦点。
                use windows_sys::Win32::UI::WindowsAndMessaging::*;
                let mut placement = WINDOWPLACEMENT::default();
                placement.length = std::mem::size_of_val(&placement) as u32;
                unsafe {
                    if GetWindowPlacement(hwnd, &mut placement) == 0 {
                        return Err("无法读取游戏窗口位置".into());
                    }
                    placement.rcNormalPosition = self.placement.rcNormalPosition;
                    if IsIconic(hwnd) != 0 {
                        placement.showCmd = SW_SHOWMINNOACTIVE as u32;
                    } else if IsZoomed(hwnd) != 0 {
                        placement.showCmd = SW_SHOWMAXIMIZED as u32;
                    } else {
                        placement.showCmd = SW_SHOWNA as u32;
                    }
                    if SetWindowPlacement(hwnd, &placement) == 0 {
                        return Err("无法恢复游戏窗口位置".into());
                    }
                }
            } else {
                self.move_to(self.original.left, self.original.top)?;
            }
            self.unmark()
        }
    }

    impl Drop for ParkedWindow {
        fn drop(&mut self) {
            if let Err(error) = self.restore() {
                log::warn!("自动还原窗口失败：{error}");
                let _ = self.unmark();
            }
        }
    }
}
