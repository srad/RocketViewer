use rv_domain::{
    AppError, ColorSpaceKind, DecodedImage, DomainResult, ExifInfo, ImageFormatKind, MediaMetadata,
    PlatformShell, WallpaperStyle,
};
use std::borrow::Cow;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(windows)]
fn configure_hidden_command(cmd: &mut Command) -> &mut Command {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(CREATE_NO_WINDOW)
}

pub fn file_path_to_uri(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let mut out = String::from("file://");
    for byte in raw.as_bytes() {
        let ch = *byte as char;
        if ch.is_ascii_alphanumeric() || matches!(ch, '/' | '-' | '_' | '.' | '~' | ':') {
            out.push(ch);
        } else {
            out.push_str(&format!("%{:02X}", byte));
        }
    }
    out
}

pub fn parse_reg_query_value(stdout: &str, value_name: &str) -> Option<String> {
    for line in stdout.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.len() >= 3 && tokens[0].eq_ignore_ascii_case(value_name) {
            return Some(tokens[2..].join(" "));
        }
    }
    None
}

pub fn normalize_association_extensions(extensions: &[&str]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for ext in extensions {
        let trimmed = ext.trim().trim_start_matches('.').to_ascii_lowercase();
        if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_alphanumeric()) {
            continue;
        }
        let dotted = format!(".{trimmed}");
        if seen.insert(dotted.clone()) {
            out.push(dotted);
        }
    }
    out
}

pub fn image_mime_types_for_extensions(extensions: &[&str]) -> Vec<&'static str> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for ext in extensions {
        let cleaned = ext.trim().trim_start_matches('.').to_ascii_lowercase();
        let mimes: &[&'static str] = match cleaned.as_str() {
            "png" => &["image/png"],
            "apng" => &["image/apng", "image/png"],
            "jpg" | "jpeg" | "jpe" | "jfif" => &["image/jpeg"],
            "webp" => &["image/webp"],
            "gif" => &["image/gif"],
            "bmp" | "dib" => &["image/bmp"],
            "tif" | "tiff" => &["image/tiff"],
            "tga" => &["image/x-tga"],
            "qoi" => &["image/qoi"],
            "ico" | "cur" => &["image/vnd.microsoft.icon", "image/x-icon"],
            "hdr" => &["image/vnd.radiance"],
            "ppm" => &["image/x-portable-pixmap"],
            "pgm" => &["image/x-portable-graymap"],
            "pbm" => &["image/x-portable-bitmap"],
            "pnm" => &["image/x-portable-anymap"],
            "svg" => &["image/svg+xml"],
            "dng" => &["image/x-adobe-dng"],
            "cr2" => &["image/x-canon-cr2"],
            "cr3" => &["image/x-canon-cr3"],
            "nef" => &["image/x-nikon-nef"],
            "arw" => &["image/x-sony-arw"],
            "raf" => &["image/x-fuji-raf"],
            "orf" => &["image/x-olympus-orf"],
            "rw2" => &["image/x-panasonic-rw2"],
            _ => &[],
        };
        for &mime in mimes {
            if seen.insert(mime) {
                out.push(mime);
            }
        }
    }
    out
}

pub fn render_linux_desktop_entry(exe_path: &Path, mime_types: &[&str]) -> String {
    let escaped_exe = exe_path
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    let mime_list = if mime_types.is_empty() {
        String::new()
    } else {
        format!("{};", mime_types.join(";"))
    };
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=RocketViewer\n\
         Comment=Fast GPU-accelerated image viewer and non-destructive editor\n\
         Exec=\"{escaped_exe}\" %f\n\
         Terminal=false\n\
         Categories=Graphics;Viewer;\n\
         MimeType={mime_list}\n"
    )
}

pub fn windows_register_associations_script() -> &'static str {
    r#"$ErrorActionPreference = 'Stop'
$progId = 'RocketViewer.Image'
$exePath = $env:RV_EXE_PATH
$exeName = $env:RV_EXE_NAME
$exts = @($env:RV_IMAGE_EXTS -split ';' | Where-Object { $_ -match '^\.[a-z0-9]+$' })
if ([string]::IsNullOrWhiteSpace($exePath) -or $exts.Count -eq 0) {
    throw 'Missing executable path or supported image extensions'
}

$progKey = "HKCU:\Software\Classes\$progId"
New-Item -Path "$progKey\DefaultIcon" -Force | Out-Null
New-Item -Path "$progKey\shell\open\command" -Force | Out-Null
New-Item -Path "$progKey\Application" -Force | Out-Null
Set-ItemProperty -LiteralPath $progKey -Name '(Default)' -Value 'RocketViewer Image'
Set-ItemProperty -LiteralPath "$progKey\DefaultIcon" -Name '(Default)' -Value "`"$exePath`",0"
Set-ItemProperty -LiteralPath "$progKey\shell\open\command" -Name '(Default)' -Value "`"$exePath`" `"%1`""
Set-ItemProperty -LiteralPath "$progKey\Application" -Name 'ApplicationName' -Value 'RocketViewer'
Set-ItemProperty -LiteralPath "$progKey\Application" -Name 'ApplicationDescription' -Value 'Fast GPU-accelerated image viewer and non-destructive editor'

$hasAppKey = -not [string]::IsNullOrWhiteSpace($exeName)
if ($hasAppKey) {
    $appKey = "HKCU:\Software\Classes\Applications\$exeName"
    New-Item -Path "$appKey\shell\open\command" -Force | Out-Null
    New-Item -Path "$appKey\SupportedTypes" -Force | Out-Null
    Set-ItemProperty -LiteralPath $appKey -Name 'FriendlyAppName' -Value 'RocketViewer'
    Set-ItemProperty -LiteralPath "$appKey\shell\open\command" -Name '(Default)' -Value "`"$exePath`" `"%1`""
}

$capKey = 'HKCU:\Software\RocketViewer\Capabilities'
$assocKey = "$capKey\FileAssociations"
New-Item -Path $assocKey -Force | Out-Null
Set-ItemProperty -LiteralPath $capKey -Name 'ApplicationName' -Value 'RocketViewer'
Set-ItemProperty -LiteralPath $capKey -Name 'ApplicationDescription' -Value 'Fast GPU-accelerated image viewer and non-destructive editor'

foreach ($ext in $exts) {
    Set-ItemProperty -LiteralPath $assocKey -Name $ext -Value $progId
    $extKey = "HKCU:\Software\Classes\$ext"
    New-Item -Path "$extKey\OpenWithProgids" -Force | Out-Null
    Set-ItemProperty -LiteralPath $extKey -Name '(Default)' -Value $progId
    Set-ItemProperty -LiteralPath "$extKey\OpenWithProgids" -Name $progId -Value ''
    if ($hasAppKey) {
        Set-ItemProperty -LiteralPath "HKCU:\Software\Classes\Applications\$exeName\SupportedTypes" -Name $ext -Value ''
    }
}

New-Item -Path 'HKCU:\Software\RegisteredApplications' -Force | Out-Null
Set-ItemProperty -LiteralPath 'HKCU:\Software\RegisteredApplications' -Name 'RocketViewer' -Value 'Software\RocketViewer\Capabilities'

try {
    Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; public class RvAssocNotify { [DllImport("shell32.dll")] public static extern void SHChangeNotify(int wEventId, uint uFlags, IntPtr dwItem1, IntPtr dwItem2); }' -ErrorAction Stop
    [RvAssocNotify]::SHChangeNotify(0x08000000, 0, [IntPtr]::Zero, [IntPtr]::Zero)
} catch {}

try {
    Start-Process 'ms-settings:defaultapps?registeredAppUser=RocketViewer' -ErrorAction Stop
} catch {
    try { Start-Process 'ms-settings:defaultapps' -ErrorAction Stop } catch {}
}
"#
}

#[cfg(windows)]
fn clean_windows_path(path: &Path) -> String {
    let resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let s = resolved.to_string_lossy();
    let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
    stripped.replace('/', "\\")
}

#[derive(Debug, Default)]
pub struct SystemPlatformShell;

impl PlatformShell for SystemPlatformShell {
    fn open_with(&self, path: &Path) -> DomainResult<()> {
        #[cfg(windows)]
        {
            Command::new("rundll32.exe")
                .arg("shell32.dll,OpenAs_RunDLL")
                .arg(path)
                .spawn()
                .map_err(|e| AppError::OsActionFailed {
                    action: "open_with".into(),
                    reason: e.to_string(),
                })?;
            Ok(())
        }
        #[cfg(not(windows))]
        {
            Command::new("xdg-open")
                .arg(path)
                .spawn()
                .map_err(|e| AppError::OsActionFailed {
                    action: "open_with".into(),
                    reason: e.to_string(),
                })?;
            Ok(())
        }
    }

    fn reveal_in_file_manager(&self, path: &Path) -> DomainResult<()> {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let clean = clean_windows_path(path);
            if clean.contains('"') {
                return Err(AppError::OsActionFailed {
                    action: "reveal_in_file_manager".into(),
                    reason: "invalid quote character in Windows path".into(),
                });
            }
            Command::new("explorer.exe")
                .raw_arg(format!("/select,\"{clean}\""))
                .spawn()
                .map_err(|e| {
                    tracing::warn!(path = %path.display(), error = %e, "reveal_in_file_manager failed");
                    AppError::OsActionFailed {
                        action: "reveal_in_file_manager".into(),
                        reason: e.to_string(),
                    }
                })?;
            Ok(())
        }
        #[cfg(not(windows))]
        {
            let dir = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            self.open_directory(dir)
        }
    }

    fn open_directory(&self, dir: &Path) -> DomainResult<()> {
        #[cfg(windows)]
        {
            let clean = clean_windows_path(dir);
            Command::new("explorer.exe")
                .arg(clean)
                .spawn()
                .map_err(|e| AppError::OsActionFailed {
                    action: "open_directory".into(),
                    reason: e.to_string(),
                })?;
            Ok(())
        }
        #[cfg(not(windows))]
        {
            Command::new("xdg-open")
                .arg(dir)
                .spawn()
                .map_err(|e| AppError::OsActionFailed {
                    action: "open_directory".into(),
                    reason: e.to_string(),
                })?;
            Ok(())
        }
    }

    fn trash_file(&self, path: &Path) -> DomainResult<()> {
        trash::delete(path).map_err(|e| AppError::OsActionFailed {
            action: "trash_file".into(),
            reason: e.to_string(),
        })
    }

    fn rename_file(&self, from: &Path, to: &Path) -> DomainResult<()> {
        let same_case_only = cfg!(windows)
            && from
                .to_string_lossy()
                .replace('/', "\\")
                .eq_ignore_ascii_case(&to.to_string_lossy().replace('/', "\\"));
        if to.exists() && !same_case_only {
            return Err(AppError::Io {
                path: to.to_path_buf(),
                reason: "destination file already exists".into(),
            });
        }
        fs::rename(from, to).map_err(|e| {
            tracing::warn!(from = %from.display(), to = %to.display(), error = %e, "rename_file failed");
            AppError::Io {
                path: from.to_path_buf(),
                reason: e.to_string(),
            }
        })
    }

    fn set_wallpaper(&self, path: &Path, style: WallpaperStyle) -> DomainResult<()> {
        #[cfg(windows)]
        {
            let style_code = match style {
                WallpaperStyle::Center => "0",
                WallpaperStyle::Tile => "0",
                WallpaperStyle::Stretch => "2",
                WallpaperStyle::Fit => "6",
                WallpaperStyle::Fill => "10",
                WallpaperStyle::Span => "22",
            };
            let tile_flag = if matches!(style, WallpaperStyle::Tile) {
                "1"
            } else {
                "0"
            };
            let ps = format!(
                r#"Set-ItemProperty -Path 'HKCU:\Control Panel\Desktop' -Name WallpaperStyle -Value '{style_code}'; Set-ItemProperty -Path 'HKCU:\Control Panel\Desktop' -Name TileWallpaper -Value '{tile_flag}'; Add-Type -TypeDefinition 'using System.Runtime.InteropServices; public class RvWall {{ [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int SystemParametersInfo(int uAction, int uParam, string lpvParam, int fuWinIni); }}'; [RvWall]::SystemParametersInfo(20, 0, $env:RV_MEDIA_PATH, 3) | Out-Null"#
            );
            let clean = clean_windows_path(path);
            let mut cmd = Command::new("powershell.exe");
            configure_hidden_command(&mut cmd)
                .env("RV_MEDIA_PATH", clean)
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-WindowStyle",
                    "Hidden",
                    "-Command",
                    &ps,
                ]);
            let status = cmd.status().map_err(|e| {
                tracing::warn!(path = %path.display(), error = %e, "set_wallpaper spawn failed");
                AppError::OsActionFailed {
                    action: "set_wallpaper".into(),
                    reason: e.to_string(),
                }
            })?;
            if !status.success() {
                return Err(AppError::OsActionFailed {
                    action: "set_wallpaper".into(),
                    reason: format!("PowerShell exited with status {status}"),
                });
            }
            Ok(())
        }
        #[cfg(not(windows))]
        {
            let _ = style;
            let uri = file_path_to_uri(path);
            let _ = Command::new("gsettings")
                .args([
                    "set",
                    "org.gnome.desktop.background",
                    "picture-uri-dark",
                    &uri,
                ])
                .status();
            let status = Command::new("gsettings")
                .args(["set", "org.gnome.desktop.background", "picture-uri", &uri])
                .status()
                .map_err(|e| {
                    tracing::warn!(path = %path.display(), error = %e, "set_wallpaper failed");
                    AppError::OsActionFailed {
                        action: "set_wallpaper".into(),
                        reason: e.to_string(),
                    }
                })?;
            if !status.success() {
                return Err(AppError::OsActionFailed {
                    action: "set_wallpaper".into(),
                    reason: format!("gsettings exited with status {status}"),
                });
            }
            Ok(())
        }
    }

    fn set_lockscreen(&self, path: &Path) -> DomainResult<()> {
        #[cfg(windows)]
        {
            let clean = clean_windows_path(path);
            let ps = r#"[Windows.System.UserProfile.LockScreen,Windows.System.UserProfile,ContentType=WindowsRuntime] | Out-Null; [Windows.Storage.StorageFile,Windows.Storage,ContentType=WindowsRuntime] | Out-Null; $f = [Windows.Storage.StorageFile]::GetFileFromPathAsync($env:RV_MEDIA_PATH).GetAwaiter().GetResult(); [Windows.System.UserProfile.LockScreen]::SetImageFileAsync($f).GetAwaiter().GetResult()"#;
            let mut cmd = Command::new("powershell.exe");
            configure_hidden_command(&mut cmd)
                .env("RV_MEDIA_PATH", clean)
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-WindowStyle",
                    "Hidden",
                    "-Command",
                    ps,
                ]);
            let status = cmd.status().map_err(|e| {
                tracing::warn!(path = %path.display(), error = %e, "set_lockscreen spawn failed");
                AppError::OsActionFailed {
                    action: "set_lockscreen".into(),
                    reason: e.to_string(),
                }
            })?;
            if !status.success() {
                return Err(AppError::OsActionFailed {
                    action: "set_lockscreen".into(),
                    reason: "Lock Screen update rejected or restricted by Windows policy".into(),
                });
            }
            Ok(())
        }
        #[cfg(not(windows))]
        {
            let uri = file_path_to_uri(path);
            let status = Command::new("gsettings")
                .args(["set", "org.gnome.desktop.screensaver", "picture-uri", &uri])
                .status()
                .map_err(|e| {
                    tracing::warn!(path = %path.display(), error = %e, "set_lockscreen failed");
                    AppError::OsActionFailed {
                        action: "set_lockscreen".into(),
                        reason: e.to_string(),
                    }
                })?;
            if !status.success() {
                return Err(AppError::OsActionFailed {
                    action: "set_lockscreen".into(),
                    reason: format!("gsettings exited with status {status}"),
                });
            }
            Ok(())
        }
    }

    fn copy_image_to_clipboard(&self, image: &DecodedImage) -> DomainResult<()> {
        let mut clipboard = arboard::Clipboard::new().map_err(|e| AppError::OsActionFailed {
            action: "copy_image_to_clipboard".into(),
            reason: e.to_string(),
        })?;
        clipboard
            .set_image(arboard::ImageData {
                width: image.width as usize,
                height: image.height as usize,
                bytes: Cow::Borrowed(&image.rgba),
            })
            .map_err(|e| AppError::OsActionFailed {
                action: "copy_image_to_clipboard".into(),
                reason: e.to_string(),
            })
    }

    fn copy_text_to_clipboard(&self, text: &str) -> DomainResult<()> {
        let mut clipboard = arboard::Clipboard::new().map_err(|e| AppError::OsActionFailed {
            action: "copy_text_to_clipboard".into(),
            reason: e.to_string(),
        })?;
        clipboard
            .set_text(text.to_string())
            .map_err(|e| AppError::OsActionFailed {
                action: "copy_text_to_clipboard".into(),
                reason: e.to_string(),
            })
    }

    fn read_image_from_clipboard(&self) -> DomainResult<Option<DecodedImage>> {
        let mut clipboard = arboard::Clipboard::new().map_err(|e| AppError::OsActionFailed {
            action: "read_image_from_clipboard".into(),
            reason: e.to_string(),
        })?;
        let Ok(img) = clipboard.get_image() else {
            return Ok(None);
        };
        let width = img.width as u32;
        let height = img.height as u32;
        let rgba = img.bytes.into_owned();
        let metadata = MediaMetadata {
            path: PathBuf::from("clipboard.png"),
            file_size_bytes: rgba.len() as u64,
            width,
            height,
            format: ImageFormatKind::Png,
            bit_depth: 8,
            color_space: ColorSpaceKind::Srgb,
            exif: ExifInfo::default(),
            modified_timestamp_iso: None,
            is_animated: false,
            frame_count: 1,
            is_read_only: false,
        };
        Ok(Some(DecodedImage {
            width,
            height,
            rgba,
            metadata,
        }))
    }

    fn pick_save_path(&self, suggested_path: &Path) -> DomainResult<Option<PathBuf>> {
        let mut dialog = rfd::FileDialog::new();
        if let Some(parent) = suggested_path.parent().filter(|p| p.exists()) {
            dialog = dialog.set_directory(parent);
        }
        if let Some(name) = suggested_path.file_name().and_then(|n| n.to_str()) {
            dialog = dialog.set_file_name(name);
        }
        Ok(dialog.save_file())
    }

    fn register_image_file_associations(&self, extensions: &[&str]) -> DomainResult<()> {
        let normalized = normalize_association_extensions(extensions);
        if normalized.is_empty() {
            return Err(AppError::OsActionFailed {
                action: "register_image_file_associations".into(),
                reason: "no supported image extensions provided".into(),
            });
        }

        let exe_path = std::env::current_exe().map_err(|e| AppError::OsActionFailed {
            action: "register_image_file_associations".into(),
            reason: format!("failed to locate executable: {e}"),
        })?;

        #[cfg(windows)]
        {
            let clean_exe = clean_windows_path(&exe_path);
            if clean_exe.is_empty() || clean_exe.contains('"') {
                return Err(AppError::OsActionFailed {
                    action: "register_image_file_associations".into(),
                    reason: "invalid executable path for Windows registry".into(),
                });
            }
            let exe_name = Path::new(&clean_exe)
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|n| !n.contains(['"', '*', '?', '[', ']', '\\', '/']))
                .unwrap_or("");

            let mut cmd = Command::new("powershell.exe");
            configure_hidden_command(&mut cmd)
                .env("RV_EXE_PATH", &clean_exe)
                .env("RV_EXE_NAME", exe_name)
                .env("RV_IMAGE_EXTS", normalized.join(";"))
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-WindowStyle",
                    "Hidden",
                    "-Command",
                    windows_register_associations_script(),
                ]);
            let output = cmd.output().map_err(|e| {
                tracing::warn!(error = %e, "register_image_file_associations spawn failed");
                AppError::OsActionFailed {
                    action: "register_image_file_associations".into(),
                    reason: e.to_string(),
                }
            })?;
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                let reason = if stderr.is_empty() {
                    format!("PowerShell exited with status {}", output.status)
                } else {
                    stderr
                };
                tracing::warn!(reason = %reason, "register_image_file_associations failed");
                return Err(AppError::OsActionFailed {
                    action: "register_image_file_associations".into(),
                    reason,
                });
            }
            Ok(())
        }

        #[cfg(target_os = "linux")]
        {
            let mime_types = image_mime_types_for_extensions(extensions);
            if mime_types.is_empty() {
                return Err(AppError::OsActionFailed {
                    action: "register_image_file_associations".into(),
                    reason: "no image MIME types matched".into(),
                });
            }
            let apps_dir = std::env::var_os("XDG_DATA_HOME")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .or_else(|| {
                    std::env::var_os("HOME")
                        .filter(|v| !v.is_empty())
                        .map(|h| PathBuf::from(h).join(".local").join("share"))
                })
                .ok_or_else(|| AppError::OsActionFailed {
                    action: "register_image_file_associations".into(),
                    reason: "could not resolve XDG_DATA_HOME or HOME".into(),
                })?
                .join("applications");

            fs::create_dir_all(&apps_dir).map_err(|e| AppError::OsActionFailed {
                action: "register_image_file_associations".into(),
                reason: format!("failed to create {}: {e}", apps_dir.display()),
            })?;

            let desktop_file = apps_dir.join("rocketviewer.desktop");
            let content = render_linux_desktop_entry(&exe_path, &mime_types);
            fs::write(&desktop_file, content).map_err(|e| AppError::OsActionFailed {
                action: "register_image_file_associations".into(),
                reason: format!("failed to write {}: {e}", desktop_file.display()),
            })?;

            let _ = Command::new("update-desktop-database")
                .arg(&apps_dir)
                .status();

            let status = Command::new("xdg-mime")
                .arg("default")
                .arg("rocketviewer.desktop")
                .args(&mime_types)
                .status()
                .map_err(|e| AppError::OsActionFailed {
                    action: "register_image_file_associations".into(),
                    reason: format!("xdg-mime failed: {e}"),
                })?;
            if !status.success() {
                return Err(AppError::OsActionFailed {
                    action: "register_image_file_associations".into(),
                    reason: format!("xdg-mime exited with status {status}"),
                });
            }
            Ok(())
        }

        #[cfg(all(not(windows), not(target_os = "linux")))]
        {
            let _ = exe_path;
            Err(AppError::OsActionFailed {
                action: "register_image_file_associations".into(),
                reason: "Automatic file association is supported on Windows and Linux. On macOS, use Finder Get Info -> Open with -> Change All.".into(),
            })
        }
    }

    fn system_theme_is_dark(&self) -> bool {
        #[cfg(windows)]
        {
            let mut cmd = Command::new("reg.exe");
            configure_hidden_command(&mut cmd).args([
                "query",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
                "/v",
                "AppsUseLightTheme",
            ]);
            if let Ok(out) = cmd.output() {
                let text = String::from_utf8_lossy(&out.stdout);
                return parse_reg_query_value(&text, "AppsUseLightTheme")
                    .is_some_and(|v| v.eq_ignore_ascii_case("0x0") || v == "0");
            }
            false
        }
        #[cfg(not(windows))]
        {
            let output = Command::new("gsettings")
                .args(["get", "org.gnome.desktop.interface", "color-scheme"])
                .output();
            if let Ok(out) = output {
                let text = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
                return text.contains("dark");
            }
            false
        }
    }

    fn reduced_motion_enabled(&self) -> bool {
        #[cfg(windows)]
        {
            let mut cmd = Command::new("reg.exe");
            configure_hidden_command(&mut cmd).args([
                "query",
                r"HKCU\Control Panel\Desktop\WindowMetrics",
                "/v",
                "MinAnimate",
            ]);
            if let Ok(out) = cmd.output() {
                let text = String::from_utf8_lossy(&out.stdout);
                return parse_reg_query_value(&text, "MinAnimate").is_some_and(|v| v.trim() == "0");
            }
            false
        }
        #[cfg(not(windows))]
        {
            let output = Command::new("gsettings")
                .args(["get", "org.gnome.desktop.interface", "enable-animations"])
                .output();
            if let Ok(out) = output {
                let text = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
                return text.contains("false");
            }
            false
        }
    }
}

#[derive(Debug, Default)]
pub struct MockPlatformShell {
    pub calls: Mutex<Vec<String>>,
    pub dark_mode: bool,
    pub reduced_motion: bool,
    pub next_save_path: Mutex<Option<PathBuf>>,
    pub clipboard_image: Mutex<Option<DecodedImage>>,
    pub fail_next_action: Mutex<Option<String>>,
}

impl MockPlatformShell {
    pub fn new(dark_mode: bool) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            dark_mode,
            reduced_motion: false,
            next_save_path: Mutex::new(None),
            clipboard_image: Mutex::new(None),
            fail_next_action: Mutex::new(None),
        }
    }

    pub fn recorded_calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn record_or_fail(&self, label: String, action: &str) -> DomainResult<()> {
        if let Some(reason) = self.fail_next_action.lock().unwrap().take() {
            return Err(AppError::OsActionFailed {
                action: action.to_string(),
                reason,
            });
        }
        self.calls.lock().unwrap().push(label);
        Ok(())
    }
}

impl PlatformShell for MockPlatformShell {
    fn open_with(&self, path: &Path) -> DomainResult<()> {
        self.record_or_fail(format!("open_with:{}", path.display()), "open_with")
    }

    fn reveal_in_file_manager(&self, path: &Path) -> DomainResult<()> {
        self.record_or_fail(
            format!("reveal:{}", path.display()),
            "reveal_in_file_manager",
        )
    }

    fn open_directory(&self, dir: &Path) -> DomainResult<()> {
        self.record_or_fail(format!("open_dir:{}", dir.display()), "open_directory")
    }

    fn trash_file(&self, path: &Path) -> DomainResult<()> {
        self.record_or_fail(format!("trash:{}", path.display()), "trash_file")
    }

    fn rename_file(&self, from: &Path, to: &Path) -> DomainResult<()> {
        self.record_or_fail(
            format!("rename:{}->{}", from.display(), to.display()),
            "rename_file",
        )?;
        if from.exists() && !to.exists() {
            let _ = fs::rename(from, to);
        }
        Ok(())
    }

    fn set_wallpaper(&self, path: &Path, style: WallpaperStyle) -> DomainResult<()> {
        self.record_or_fail(
            format!("wallpaper:{}:{style:?}", path.display()),
            "set_wallpaper",
        )
    }

    fn set_lockscreen(&self, path: &Path) -> DomainResult<()> {
        self.record_or_fail(format!("lockscreen:{}", path.display()), "set_lockscreen")
    }

    fn copy_image_to_clipboard(&self, image: &DecodedImage) -> DomainResult<()> {
        *self.clipboard_image.lock().unwrap() = Some(image.clone());
        self.record_or_fail(
            format!("clipboard:{}x{}", image.width, image.height),
            "copy_image_to_clipboard",
        )
    }

    fn copy_text_to_clipboard(&self, text: &str) -> DomainResult<()> {
        self.record_or_fail(format!("copy_text:{text}"), "copy_text_to_clipboard")
    }

    fn read_image_from_clipboard(&self) -> DomainResult<Option<DecodedImage>> {
        self.calls.lock().unwrap().push("paste_image".into());
        let img = self.clipboard_image.lock().unwrap().clone().map(|mut img| {
            img.metadata.path = PathBuf::from("clipboard.png");
            img
        });
        Ok(img)
    }

    fn pick_save_path(&self, _suggested_path: &Path) -> DomainResult<Option<PathBuf>> {
        self.calls.lock().unwrap().push("pick_save_path".into());
        Ok(self.next_save_path.lock().unwrap().clone())
    }

    fn register_image_file_associations(&self, extensions: &[&str]) -> DomainResult<()> {
        self.record_or_fail(
            format!("register_image_associations:{}", extensions.join(",")),
            "register_image_file_associations",
        )
    }

    fn system_theme_is_dark(&self) -> bool {
        self.dark_mode
    }

    fn reduced_motion_enabled(&self) -> bool {
        self.reduced_motion
    }
}
