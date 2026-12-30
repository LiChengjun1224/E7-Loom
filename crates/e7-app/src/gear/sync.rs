use super::Inventory;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Source {
    pub file: Option<PathBuf>,
    pub paused: bool,
    #[serde(default)]
    pub library: bool,
}

impl Source {
    pub fn library() -> Self {
        Self {
            file: None,
            paused: true,
            library: true,
        }
    }

    fn config() -> PathBuf {
        crate::app::default_profile_path().with_file_name("gear-source.json")
    }

    pub fn restore() -> Self {
        read_limited(&Self::config(), 64 * 1024)
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn remember(&self) -> Result<(), String> {
        super::save_json(&Self::config(), self)
    }

    pub fn load_plan_limit() -> usize {
        read_prefs(&prefs_path())
            .plan_limit
            .clamp(super::solver::PLAN_LIMIT_MIN, super::solver::PLAN_LIMIT_MAX)
    }

    pub fn save_plan_limit(limit: usize) -> Result<(), String> {
        let clamped = limit.clamp(super::solver::PLAN_LIMIT_MIN, super::solver::PLAN_LIMIT_MAX);
        save_plan_limit_to(&prefs_path(), clamped)
    }

    pub fn load_borrow_lock_on_install() -> bool {
        read_prefs(&prefs_path()).borrow_lock_on_install
    }

    pub fn save_borrow_lock_on_install(locked: bool) -> Result<(), String> {
        save_borrow_lock_on_install_to(&prefs_path(), locked)
    }

    pub fn selected(path: PathBuf) -> Result<Self, String> {
        let path = std::path::absolute(path).map_err(|_| "无法定位装备导出文件")?;
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("txt") || ext.eq_ignore_ascii_case("json"))
        {
            return Err("请选择百里或 Fribbels 的 TXT / JSON 导出文件".into());
        }
        Ok(Self {
            file: Some(path),
            paused: false,
            library: false,
        })
    }

    #[cfg(test)]
    fn poll(&self, previous: Option<&Stamp>) -> Result<Option<Update>, String> {
        self.poll_cached(previous, &mut FailedExports::default())
    }

    pub(crate) fn poll_cached(
        &self,
        previous: Option<&Stamp>,
        failed: &mut FailedExports,
    ) -> Result<Option<Update>, String> {
        if self.paused || self.library {
            return Ok(None);
        }
        let files = if let Some(path) = &self.file {
            vec![path.clone()]
        } else {
            default_files(&documents_dir().ok_or("无法确定本机文档目录")?)
        };
        read_latest(files, previous, failed)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
struct GearPrefs {
    plan_limit: usize,
    borrow_lock_on_install: bool,
}

impl Default for GearPrefs {
    fn default() -> Self {
        Self {
            plan_limit: super::PLAN_LIMIT,
            borrow_lock_on_install: false,
        }
    }
}

fn prefs_path() -> PathBuf {
    crate::app::default_profile_path().with_file_name("gear-prefs.json")
}

fn read_prefs(path: &Path) -> GearPrefs {
    read_limited(path, 16 * 1024)
        .and_then(|bytes| serde_json::from_slice::<GearPrefs>(&bytes).ok())
        .unwrap_or_default()
}

fn update_prefs(path: &Path, mutate: impl FnOnce(&mut GearPrefs)) -> Result<(), String> {
    let mut prefs = read_prefs(path);
    mutate(&mut prefs);
    super::save_json(path, &prefs)
}

fn save_plan_limit_to(path: &Path, limit: usize) -> Result<(), String> {
    let clamped = limit.clamp(super::solver::PLAN_LIMIT_MIN, super::solver::PLAN_LIMIT_MAX);
    update_prefs(path, |prefs| prefs.plan_limit = clamped)
}

fn save_borrow_lock_on_install_to(path: &Path, locked: bool) -> Result<(), String> {
    update_prefs(path, |prefs| prefs.borrow_lock_on_install = locked)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamp {
    pub path: PathBuf,
    pub modified: SystemTime,
    size: u64,
}

impl Stamp {
    pub(crate) fn read(path: &Path) -> Option<Self> {
        if !local_path(path) {
            return None;
        }
        let metadata = fs::metadata(path).ok()?;
        metadata.is_file().then_some(Self {
            path: path.to_owned(),
            modified: metadata.modified().ok()?,
            size: metadata.len(),
        })
    }

    pub fn age(&self) -> String {
        let seconds = self.modified.elapsed().unwrap_or_default().as_secs();
        match seconds {
            0..60 => "不到 1 分钟前".into(),
            60..3600 => format!("{} 分钟前", seconds / 60),
            3600..86400 => format!("{} 小时前", seconds / 3600),
            _ => format!("{} 天前", seconds / 86400),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Update {
    pub stamp: Stamp,
    pub inventory: Arc<Inventory>,
}

// 只保存当前候选文件的稳定内容错误。读取失败、写入中、本地配装错误均可重试。
#[derive(Clone, Debug, Default)]
pub struct FailedExports(Vec<(Stamp, String)>);

fn read_latest(
    files: Vec<PathBuf>,
    previous: Option<&Stamp>,
    failed: &mut FailedExports,
) -> Result<Option<Update>, String> {
    let mut stamps: Vec<_> = files.iter().filter_map(|path| Stamp::read(path)).collect();
    failed.0.retain(|(stamp, _)| stamps.contains(stamp));
    stamps.sort_by_key(|stamp| std::cmp::Reverse(stamp.modified));
    let mut reason = "等待本机装备导出文件".to_owned();
    for stamp in stamps {
        if let Some(old) = previous {
            if old == &stamp {
                return Ok(None);
            }
            if stamp.path != old.path && stamp.modified <= old.modified {
                continue;
            }
        }
        if let Some((_, error)) = failed.0.iter().find(|(bad, _)| *bad == stamp) {
            reason.clone_from(error);
            if previous.is_some() {
                break;
            }
            continue;
        }
        let result = Inventory::load_checked(&stamp.path);
        if Stamp::read(&stamp.path).as_ref() != Some(&stamp) {
            return Err("导出文件正在写入".into());
        }
        match result {
            Ok(inventory)
                if !inventory.items.is_empty() || previous.is_none() && files.len() == 1 =>
            {
                return Ok(Some(Update {
                    stamp,
                    inventory: Arc::new(inventory),
                }));
            }
            Ok(_) => {
                reason = "导出文件没有可用装备".into();
                failed.0.push((stamp, reason.clone()));
            }
            Err(super::LoadError::Content(error)) => {
                failed.0.push((stamp, error.clone()));
                reason = error;
            }
            Err(super::LoadError::Retry(error)) => reason = error,
        }
        if previous.is_some() {
            break;
        }
    }
    Err(reason)
}

/// 仅读取用户明确选择的本机偏好来源；不调用装备轮询、不记忆或切换数据源。
pub(crate) fn fribbels_autosave() -> Option<PathBuf> {
    default_files(&documents_dir()?).into_iter().find(|path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case("autosave.json"))
            && local_path(path)
            && path.is_file()
    })
}

fn default_files(documents: &Path) -> Vec<PathBuf> {
    let default_dir = documents.join("FribbelsOptimizerSaves");
    if !local_path(&default_dir) {
        return Vec::new();
    }
    let settings = default_dir.join("settings.ini");
    let configured = if local_path(&settings) {
        read_limited(&settings, 1024 * 1024)
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .and_then(|value| value["settingDefaultPath"].as_str().map(PathBuf::from))
            .filter(|path| local_path(path))
    } else {
        None
    };
    let mut files = Vec::new();
    for dir in configured.into_iter().chain([default_dir]) {
        for name in ["autosave.json", "gear.txt"] {
            let path = dir.join(name);
            if !files.contains(&path) {
                files.push(path);
            }
        }
    }
    files
}

pub(super) fn read_limited(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= limit as usize).then_some(bytes)
}

#[cfg(windows)]
fn is_link_reparse_point(path: &Path) -> bool {
    use std::ffi::c_void;
    const INVALID_HANDLE_VALUE: *mut c_void = -1isize as *mut c_void;
    const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
    const IO_REPARSE_TAG_SYMLINK: u32 = 0xA000_000C;

    #[repr(C)]
    struct FindDataW {
        file_attributes: u32,
        creation_time: [u32; 2],
        last_access_time: [u32; 2],
        last_write_time: [u32; 2],
        file_size_high: u32,
        file_size_low: u32,
        reserved0: u32,
        reserved1: u32,
        file_name: [u16; 260],
        alternate_file_name: [u16; 14],
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn FindFirstFileW(file_name: *const u16, find_data: *mut FindDataW) -> *mut c_void;
        fn FindClose(find_file: *mut c_void) -> i32;
    }

    let wide: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let mut data: FindDataW = unsafe { std::mem::zeroed() };
    let handle = unsafe { FindFirstFileW(wide.as_ptr(), &mut data) };
    if handle == INVALID_HANDLE_VALUE {
        // 无法读取 reparse tag 时保守拦截。
        return true;
    }
    unsafe { FindClose(handle) };
    matches!(
        data.reserved0,
        IO_REPARSE_TAG_SYMLINK | IO_REPARSE_TAG_MOUNT_POINT
    )
}

#[cfg(windows)]
fn local_path(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    use std::path::{Component, Prefix};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
    }
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return false;
    };
    let (Prefix::Disk(drive) | Prefix::VerbatimDisk(drive)) = prefix.kind() else {
        return false;
    };
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir))
    {
        return false;
    }
    let root: Vec<u16> = format!("{}:\\", drive as char)
        .encode_utf16()
        .chain(Some(0))
        .collect();
    if !matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3 | 6) {
        return false;
    }
    for ancestor in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        // 跳过盘符根目录（FindFirstFileW 不能查询 `C:\`）。
        if ancestor.parent().is_none() {
            continue;
        }
        match fs::symlink_metadata(ancestor) {
            // 仅拦截符号链接/挂载点，放行 Windows 11 OneDrive 云文件过滤器目录。
            Ok(metadata)
                if metadata.file_attributes() & 0x400 != 0 && is_link_reparse_point(ancestor) =>
            {
                return false;
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
            Err(_) => return false,
        }
    }
    true
}

#[cfg(not(windows))]
fn local_path(path: &Path) -> bool {
    path.is_absolute()
        && !path
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
}

#[cfg(windows)]
fn documents_dir() -> Option<PathBuf> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStringExt;
    #[repr(C)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHGetKnownFolderPath(
            id: *const Guid,
            flags: u32,
            token: *mut c_void,
            path: *mut *mut u16,
        ) -> i32;
    }
    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoTaskMemFree(ptr: *mut c_void);
    }
    const DOCUMENTS: Guid = Guid {
        data1: 0xfdd39ad0,
        data2: 0x238f,
        data3: 0x46af,
        data4: [0xad, 0xb4, 0x6c, 0x85, 0x48, 0x03, 0x69, 0xc7],
    };
    let mut raw = std::ptr::null_mut();
    if unsafe { SHGetKnownFolderPath(&DOCUMENTS, 0, std::ptr::null_mut(), &mut raw) } < 0
        || raw.is_null()
    {
        return None;
    }
    let mut length = 0;
    while unsafe { *raw.add(length) } != 0 {
        length += 1;
    }
    let path = PathBuf::from(std::ffi::OsString::from_wide(unsafe {
        std::slice::from_raw_parts(raw, length)
    }));
    unsafe { CoTaskMemFree(raw.cast()) };
    Some(path)
}

#[cfg(not(windows))]
fn documents_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Documents"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_source_round_trips_without_polling_external_files() {
        let external: Source = serde_json::from_str(r#"{"file":null,"paused":false}"#).unwrap();
        assert_eq!(external, Source::default());
        let bytes = serde_json::to_vec(&Source::library()).unwrap();
        let library: Source = serde_json::from_slice(&bytes).unwrap();
        assert!(library.library && library.paused);
        assert!(library.poll(None).unwrap().is_none());
    }

    #[test]
    fn configured_directory_takes_priority_and_invalid_files_fall_back() {
        let root = std::env::temp_dir().join(format!(
            "fribbels-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let default_dir = root.join("FribbelsOptimizerSaves");
        let configured = root.join("custom");
        fs::create_dir_all(&default_dir).unwrap();
        fs::create_dir_all(&configured).unwrap();
        let valid = r#"{"heroes":[{"code":"c1002","artifact":"ef101"}],"items":[{"id":"a","gear":"Weapon","set":"SpeedSet","enhance":15,"level":90,"main":{"type":"Attack","value":525},"substats":[]}]}"#;
        let default_save = default_dir.join("autosave.json");
        let custom_save = configured.join("gear.txt");
        fs::write(&default_save, valid).unwrap();
        fs::write(&custom_save, valid).unwrap();
        fs::write(
            default_dir.join("settings.ini"),
            serde_json::json!({
                "settingDefaultPath": configured
            })
            .to_string(),
        )
        .unwrap();
        let load = || {
            read_latest(default_files(&root), None, &mut FailedExports::default())
                .unwrap()
                .unwrap()
        };
        let update = load();
        assert_eq!(update.stamp.path, custom_save);
        assert_eq!(update.inventory.items.len(), 1);
        assert_eq!(update.inventory.worn.len(), 1);
        let source = Source::selected(custom_save.clone()).unwrap();
        assert!(source.poll(Some(&update.stamp)).unwrap().is_none());
        fs::write(&custom_save, b"not json").unwrap();
        let mut failed = FailedExports::default();
        assert!(
            source
                .poll_cached(Some(&update.stamp), &mut failed)
                .is_err()
        );
        assert_eq!(failed.0.len(), 1);
        failed.0[0].1 = "已缓存".into();
        assert_eq!(
            source
                .poll_cached(Some(&update.stamp), &mut failed)
                .unwrap_err(),
            "已缓存"
        );
        assert_ne!(source.poll(None).unwrap_err(), "已缓存");
        assert_eq!(load().stamp.path, default_save);
        fs::write(
            &custom_save,
            r#"{"heroes":[{"code":"c1002","artifact":"ef101"}],"items":[]}"#,
        )
        .unwrap();
        assert_eq!(
            source
                .poll_cached(Some(&update.stamp), &mut failed)
                .unwrap_err(),
            "导出文件没有可用装备"
        );
        assert_eq!(failed.0.len(), 1);
        // 仅英雄数据的文件仍可手动导入。
        assert!(
            source
                .poll(None)
                .unwrap()
                .unwrap()
                .inventory
                .items
                .is_empty()
        );
        fs::write(
            &custom_save,
            valid.replace("525", "501").replace("\"a\"", "\"another\""),
        )
        .unwrap();
        let changed = source
            .poll_cached(Some(&update.stamp), &mut failed)
            .unwrap()
            .unwrap();
        assert!(failed.0.is_empty());
        assert_eq!(changed.inventory.items[0].id, "another");
        assert_ne!(changed.inventory.key(), update.inventory.key());
        let paused = Source {
            paused: true,
            ..source
        };
        assert!(paused.poll(Some(&update.stamp)).unwrap().is_none());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn gear_prefs_persist_without_clobbering() {
        let root = std::env::temp_dir().join(format!(
            "gear-prefs-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let path = root.join("gear-prefs.json");

        // 缺少文件时使用默认值
        let empty = read_prefs(&path);
        assert_eq!(empty.plan_limit, super::super::PLAN_LIMIT);
        assert!(!empty.borrow_lock_on_install);

        // 旧版配置仅含 plan_limit 时，borrow_lock_on_install 默认 false
        fs::write(&path, r#"{"plan_limit":24}"#).unwrap();
        let legacy = read_prefs(&path);
        assert_eq!(legacy.plan_limit, 24);
        assert!(!legacy.borrow_lock_on_install);

        // 保存锁定开关不覆盖 plan_limit
        save_borrow_lock_on_install_to(&path, true).unwrap();
        let after_lock = read_prefs(&path);
        assert_eq!(after_lock.plan_limit, 24);
        assert!(after_lock.borrow_lock_on_install);

        // 保存 plan_limit 不覆盖锁定开关
        save_plan_limit_to(&path, 12).unwrap();
        let after_limit = read_prefs(&path);
        assert_eq!(after_limit.plan_limit, 12);
        assert!(after_limit.borrow_lock_on_install);

        // 关闭锁定开关仍保留 plan_limit
        save_borrow_lock_on_install_to(&path, false).unwrap();
        let after_unlock = read_prefs(&path);
        assert_eq!(after_unlock.plan_limit, 12);
        assert!(!after_unlock.borrow_lock_on_install);

        // 损坏文件回退默认值
        fs::write(&path, b"{broken").unwrap();
        let fallback = read_prefs(&path);
        assert_eq!(fallback.plan_limit, super::super::PLAN_LIMIT);
        assert!(!fallback.borrow_lock_on_install);

        fs::remove_dir_all(root).unwrap();
    }
}
