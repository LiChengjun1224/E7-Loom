use super::*;

// ---------------------------------------------------------------------------
// 手机拉取（ADB）：百里在设备内写入的 pcap，不经过 PC 网络，
// 不受 PC 加速器 / 系统代理影响
// ---------------------------------------------------------------------------

fn adb_candidates() -> Vec<PathBuf> {
    #[cfg(windows)]
    const ADB_BIN: &str = "adb.exe";
    #[cfg(not(windows))]
    const ADB_BIN: &str = "adb";

    let mut list = Vec::new();
    if let Ok(value) = std::env::var("ANDROID_HOME") {
        list.push(PathBuf::from(value).join("platform-tools").join(ADB_BIN));
    }
    #[cfg(windows)]
    if let Ok(value) = std::env::var("LOCALAPPDATA") {
        list.push(PathBuf::from(value).join("Android/Sdk/platform-tools/adb.exe"));
    }
    #[cfg(windows)]
    for root in [
        r"C:\Program Files\Netease\MuMuPlayer-12.0\shell\adb.exe",
        r"C:\Program Files (x86)\Netease\MuMuPlayer-12.0\shell\adb.exe",
        r"D:\Program Files\Netease\MuMuPlayer-12.0\shell\adb.exe",
        r"C:\leidian\LDPlayer9\adb.exe",
        r"D:\leidian\LDPlayer9\adb.exe",
        r"C:\Program Files\BlueStacks_nxt\HD-Adb.exe",
    ] {
        list.push(PathBuf::from(root));
    }
    if let Some(paths) = std::env::var_os("PATH") {
        list.extend(std::env::split_paths(&paths).map(|dir| dir.join(ADB_BIN)));
    }
    list
}

fn run_adb(adb: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = std::process::Command::new(adb);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
    let output = command.args(args).output().map_err(|_| "无法运行 adb")?;
    if !output.status.success() {
        return Err(format!(
            "adb 执行失败：{}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn pull_android_capture() -> Result<PathBuf, String> {
    let adb = adb_candidates()
        .into_iter()
        .find(|path| path.is_file())
        .ok_or("未找到 adb：请安装 Android platform-tools 或启动模拟器后重试")?;
    let devices = run_adb(&adb, &["devices"])?;
    let mut connected = devices.lines().filter_map(|line| {
        let mut parts = line.split_whitespace();
        let serial = parts.next()?;
        (parts.next() == Some("device")).then_some(serial)
    });
    let device = connected
        .next()
        .ok_or("没有已连接的安卓设备或模拟器（adb devices 为空）")?;
    if connected.next().is_some() {
        return Err("检测到多个安卓设备，请仅保留要拉取的设备连接".into());
    }
    let remote_dir = "/sdcard/Android/data/top.e7bot.scanner/files/Documents/captures";
    let listing = run_adb(&adb, &["-s", device, "shell", "ls", "-t", remote_dir])?;
    let name = listing
        .lines()
        .map(str::trim)
        .find(|line| line.ends_with(".pcap"))
        .ok_or("设备上没有百里抓包文件：请先在手机/模拟器上用百里助手开始采集并登录游戏")?;
    fs::create_dir_all(capture_dir()).map_err(|_| "无法创建采集目录")?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let local = capture_dir().join(format!("android-{stamp}.pcap"));
    run_adb(
        &adb,
        &[
            "-s",
            device,
            "pull",
            &format!("{remote_dir}/{name}"),
            &local.to_string_lossy(),
        ],
    )?;
    Ok(local)
}

pub fn finish_pull() -> Result<Report, String> {
    let pcap = pull_android_capture()?;
    let report = finish_capture(&pcap, "android-vpn")?;
    // 原始包含账号数据，成功解析后删除；解析失败时保留文件以便重新导入。
    let _ = fs::remove_file(&pcap);
    Ok(report)
}
