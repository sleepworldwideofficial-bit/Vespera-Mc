use std::path::{Path, PathBuf};
use std::process::Command;

/// Windows 后台子进程隐藏控制台黑框标志（CREATE_NO_WINDOW）
#[cfg(target_os = "windows")]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 为同步子进程附加无黑框标志（非 Windows 为空操作）
pub fn apply_no_window(cmd: &mut Command) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = cmd;
    }
}

/// 为 Tokio 异步子进程附加无黑框标志（非 Windows 为空操作）
pub fn apply_no_window_tokio(cmd: &mut tokio::process::Command) {
    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = cmd;
    }
}

/// 跨平台打开文件夹
pub fn open_directory(path: &Path) {
    let _ = std::fs::create_dir_all(path);
    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("explorer.exe");
        cmd.arg(path);
        let _ = cmd.spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(path).spawn();
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let _ = Command::new("xdg-open").arg(path).spawn();
    }
}

/// 跨平台用系统默认程序打开文件
pub fn open_file_in_os(path: &Path) {
    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("cmd");
        cmd.args(["/C", "start", ""]).arg(path);
        apply_no_window(&mut cmd);
        let _ = cmd.spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(path).spawn();
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let _ = Command::new("xdg-open").arg(path).spawn();
    }
}

/// 跨平台在默认浏览器打开 URL
pub fn open_url(url: &str) {
    #[cfg(target_os = "windows")]
    {
        // cmd /C start 中需将 & 转义为 ^& 防止 URL 参数被截断
        let escaped = url.replace('&', "^&");
        let mut cmd = Command::new("cmd");
        cmd.args(["/C", "start", "", &escaped]);
        apply_no_window(&mut cmd);
        let _ = cmd.spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(url).spawn();
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let _ = Command::new("xdg-open").arg(url).spawn();
    }
}

/// 跨平台唤起系统默认邮件客户端发送反馈邮件
pub fn open_mailto(email: &str, subject: &str) {
    let mailto = format!(
        "mailto:{email}?subject={}",
        urlencoding::encode(subject)
    );
    open_url(&mailto);
}

/// 跨平台原生文件选择对话框（macOS 用 osascript，Windows 用 PowerShell STA OpenFileDialog）
pub fn pick_file(prompt: &str, filter_desc: &str, extensions: &[&str]) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let _ = filter_desc;
        let escaped_prompt = prompt.replace('"', "\\\"");
        let script = format!(r#"POSIX path of (choose file with prompt "{escaped_prompt}")"#);
        let out = Command::new("/usr/bin/osascript")
            .args(["-e", &script])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if s.is_empty() {
            return None;
        }
        let pb = PathBuf::from(s);
        if extensions.is_empty() {
            return Some(pb);
        }
        let lower = pb.to_string_lossy().to_lowercase();
        if extensions.iter().any(|ext| lower.ends_with(&format!(".{}", ext.to_lowercase()))) {
            Some(pb)
        } else {
            None
        }
    }

    #[cfg(target_os = "windows")]
    {
        let title = prompt.replace('\'', "''");
        let desc = filter_desc.replace('\'', "''");
        let pattern = if extensions.is_empty() {
            "*.*".to_string()
        } else {
            extensions
                .iter()
                .map(|e| format!("*.{e}"))
                .collect::<Vec<_>>()
                .join(";")
        };
        let ps_script = format!(
            "Add-Type -AssemblyName System.Windows.Forms; \
             $d = New-Object System.Windows.Forms.OpenFileDialog; \
             $d.Title = '{title}'; \
             $d.Filter = '{desc} ({pattern})|{pattern}|All Files (*.*)|*.*'; \
             if ($d.ShowDialog() -eq 'OK') {{ Write-Output $d.FileName }}"
        );
        let mut cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-STA", "-Command", &ps_script]);
        apply_no_window(&mut cmd);
        let out = cmd.output().ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if s.is_empty() {
            None
        } else {
            Some(PathBuf::from(s))
        }
    }

    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let _ = (prompt, filter_desc, extensions);
        None
    }
}
