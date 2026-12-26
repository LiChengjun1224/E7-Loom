//! 保存时只替换一个已完整写入并同步的同目录文件。失败时不改动原目标。
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// 只有文件确实不存在才能当成首次保存。
pub fn read_optional(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

/// 锁文件有稳定的名字，不能随数据文件一同替换。句柄关闭或进程退出即释放。
pub fn lock_writer(path: &Path) -> io::Result<File> {
    ensure_parent(path)?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    file.lock()?;
    Ok(file)
}

fn ensure_parent(path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    Ok(())
}

pub fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    publish(
        path,
        |file| file.write_all(bytes),
        |temp| rename(temp, path),
    )
}

/// 流式写入临时文件，避免为每张截图再分配完整的内存副本。
pub fn copy_replace(from: &Path, path: &Path) -> io::Result<()> {
    let mut source = File::open(from)?;
    let length = source.metadata()?.len();
    publish(
        path,
        |file| {
            if io::copy(&mut source, file)? != length {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            Ok(())
        },
        |temp| rename(temp, path),
    )
}

fn rename(temp: &Path, path: &Path) -> io::Result<()> {
    for delay in [10, 20, 40, 80, 160] {
        match fs::rename(temp, path) {
            Err(err) if cfg!(windows) && matches!(err.raw_os_error(), Some(5 | 32)) => {
                std::thread::sleep(std::time::Duration::from_millis(delay));
            }
            result => return result,
        }
    }
    fs::rename(temp, path)
}

/// 转换命令承诺不覆盖已有文件。硬链接在提交瞬间原子地检查目标是否存在。
pub fn create_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    publish(
        path,
        |file| file.write_all(bytes),
        |temp| {
            fs::hard_link(temp, path)?;
            remove_temp(temp);
            Ok(())
        },
    )
}

fn publish(
    path: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
    commit: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    ensure_parent(path)?;
    let (temp, mut file) = loop {
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let temp = path.with_added_extension(format!("{}.{seq}.tmp", std::process::id()));
        match File::create_new(&temp) {
            Ok(file) => break (temp, file),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    };
    let result = write(&mut file).and_then(|()| file.sync_all());
    drop(file);
    let result = result.and_then(|()| commit(&temp));
    if result.is_err() {
        remove_temp(&temp);
    }
    result
}

fn remove_temp(temp: &Path) {
    if let Err(err) = fs::remove_file(temp) {
        if err.kind() != io::ErrorKind::NotFound {
            log::warn!("无法清理临时文件 {}: {err}", temp.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_write_or_commit_keeps_last_good_file() {
        let dir = crate::testing::temp_root().join(format!("publish-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("带空格 的配置.json");
        replace(&path, b"old").unwrap();
        for fail_write in [true, false] {
            let result = publish(
                &path,
                |file| {
                    file.write_all(b"partial")?;
                    if fail_write {
                        return Err(io::ErrorKind::StorageFull.into());
                    }
                    Ok(())
                },
                |_| {
                    assert!(!fail_write);
                    Err(io::ErrorKind::PermissionDenied.into())
                },
            );
            assert_eq!(
                result.unwrap_err().kind(),
                if fail_write {
                    io::ErrorKind::StorageFull
                } else {
                    io::ErrorKind::PermissionDenied
                }
            );
            assert_eq!(fs::read(&path).unwrap(), b"old");
            assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        }
        let source = dir.join("source.png");
        create_new(&source, b"previous file").unwrap();
        let output = dir.join("export.png");
        copy_replace(&source, &output).unwrap();
        assert_eq!(fs::read(&output).unwrap(), b"previous file");
        assert!(copy_replace(&dir.join("missing"), &output).is_err());
        assert_eq!(fs::read(&output).unwrap(), b"previous file");
        assert!(create_new(&path, b"new").is_err());
        assert_eq!(fs::read(&path).unwrap(), b"old");
        assert!(read_optional(&dir).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
