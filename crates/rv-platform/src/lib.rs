pub mod natural_sort;
pub mod navigator;
pub mod shell;
pub mod watcher;

pub use natural_sort::natural_cmp;
pub use navigator::FsDirectoryNavigator;
pub use shell::{MockPlatformShell, SystemPlatformShell};
pub use watcher::DirectoryWatcher;

#[cfg(test)]
mod tests {
    use super::*;
    use rv_domain::{
        ColorSpaceKind, DecodedImage, DirectoryNavigator, ExifInfo, FsChangeEvent, ImageFormatKind,
        MediaMetadata, PlatformShell, WallpaperStyle,
    };
    use std::fs;
    use std::path::PathBuf;
    use tempfile::tempdir;

    #[test]
    fn portable_packages_and_linux_launcher_match_the_media_catalogue() {
        let dir = tempdir().unwrap();
        let exe = dir.path().join("rocketviewer");
        assert!(!shell::portable_executable(&exe));
        for marker in ["RocketViewer.portable", "RocketViewer.AppImage"] {
            let path = dir.path().join(marker);
            fs::write(&path, []).unwrap();
            assert!(shell::portable_executable(&exe));
            fs::remove_file(path).unwrap();
        }
        let mut formats = ImageFormatKind::supported_image_extensions().to_vec();
        formats.extend_from_slice(rv_domain::media::SUPPORTED_VIDEO_EXTENSIONS);
        for ext in &formats {
            assert!(!shell::image_mime_types_for_extensions(&[ext]).is_empty());
        }
        let mime = shell::image_mime_types_for_extensions(&formats).join(";");
        let entry = include_str!("../../../packaging/linux/rocketviewer.desktop");
        assert!(entry
            .lines()
            .any(|line| line == format!("MimeType={mime};")));
        assert!(entry.lines().any(|line| line == "Icon=rocketviewer"));
    }

    #[test]
    fn natural_sort_and_navigator_full_lifecycle() {
        let mut names = vec!["photo10.jpg", "photo2.jpg", "Photo1.jpg", "photo01.jpg"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            names,
            vec!["photo01.jpg", "Photo1.jpg", "photo2.jpg", "photo10.jpg"]
        );

        let dir = tempdir().unwrap();
        let f1 = dir.path().join("img1.png");
        let f2 = dir.path().join("img2.jpg");
        let f10 = dir.path().join("img10.webp");
        for p in [&f1, &f2, &f10] {
            fs::write(p, b"data").unwrap();
        }

        let mut nav = FsDirectoryNavigator::new();
        assert_eq!(nav.open_file(&f2).unwrap(), 1);
        assert_eq!(nav.last_path(), Some(f10.clone()));
        assert_eq!(nav.first_path(), Some(f1.clone()));
        assert_eq!(nav.next_path(false), Some(f2.clone()));
        assert_eq!(nav.prev_path(true), Some(f1.clone()));
        nav.apply_fs_event(&FsChangeEvent::Created(dir.path().join("img0.png")));
        assert_eq!(nav.len(), 4);
        assert!(nav.remove_current_and_advance().is_some());
    }

    #[test]
    fn mock_platform_shell_supports_extended_actions_and_clipboard_path() {
        let shell = MockPlatformShell::new(true);
        assert!(shell.system_theme_is_dark());
        assert!(!shell.reduced_motion_enabled());

        let p = PathBuf::from("photo.png");
        shell.open_with(&p).unwrap();
        shell.reveal_in_file_manager(&p).unwrap();
        shell
            .open_directory(PathBuf::from("logs").as_path())
            .unwrap();
        shell.copy_text_to_clipboard("C:\\photo.png").unwrap();
        shell.set_wallpaper(&p, WallpaperStyle::Fill).unwrap();
        shell.set_lockscreen(&p).unwrap();

        let img = DecodedImage {
            width: 2,
            height: 2,
            rgba: [255; 16].into(),
            metadata: MediaMetadata {
                path: p.clone(),
                file_size_bytes: 16,
                width: 2,
                height: 2,
                format: ImageFormatKind::Png,
                bit_depth: 8,
                color_space: ColorSpaceKind::Srgb,
                exif: ExifInfo::default(),
                modified_timestamp_iso: None,
                is_animated: false,
                frame_count: 1,
                is_read_only: false,
            },
        };
        shell.copy_image_to_clipboard(&img).unwrap();
        let pasted = shell.read_image_from_clipboard().unwrap().unwrap();
        assert_eq!(pasted.width, 2);
        assert_eq!(pasted.metadata.path, PathBuf::from("clipboard.png"));
        assert!(shell.recorded_calls().len() >= 8);
    }

    #[test]
    fn watcher_rename_modes_navigator_rename_tracking_and_shell_helpers() {
        use notify::event::{ModifyKind, RenameMode};
        use notify::{Event, EventKind};
        use shell::{file_path_to_uri, parse_reg_query_value};
        use watcher::translate_notify_event;

        let from_ev = Event {
            kind: EventKind::Modify(ModifyKind::Name(RenameMode::From)),
            paths: vec![PathBuf::from("old.png")],
            attrs: Default::default(),
        };
        assert_eq!(
            translate_notify_event(from_ev),
            vec![FsChangeEvent::Deleted(PathBuf::from("old.png"))]
        );
        let to_ev = Event {
            kind: EventKind::Modify(ModifyKind::Name(RenameMode::To)),
            paths: vec![PathBuf::from("new.png")],
            attrs: Default::default(),
        };
        assert_eq!(
            translate_notify_event(to_ev),
            vec![FsChangeEvent::Created(PathBuf::from("new.png"))]
        );

        // Navigator follows renamed active file to its new sorted index
        let dir = tempdir().unwrap();
        let a = dir.path().join("a.png");
        let b = dir.path().join("b.png");
        let z = dir.path().join("z.png");
        fs::write(&a, b"1").unwrap();
        fs::write(&b, b"2").unwrap();
        let mut nav = FsDirectoryNavigator::new();
        nav.open_file(&a).unwrap();
        assert_eq!(nav.current_path(), Some(a.as_path()));
        nav.apply_fs_event(&FsChangeEvent::Renamed {
            from: a.clone(),
            to: z.clone(),
        });
        assert_eq!(nav.current_path(), Some(z.as_path()));
        assert_eq!(nav.current_index(), Some(1));

        // Shell helpers
        assert_eq!(
            file_path_to_uri(std::path::Path::new("/home/me/my photo #1.png")),
            "file:///home/me/my%20photo%20%231.png"
        );
        let reg_out =
            "\nHKEY_CURRENT_USER\\...\\Personalize\n    AppsUseLightTheme\tREG_DWORD\t0x0\n";
        assert_eq!(
            parse_reg_query_value(reg_out, "AppsUseLightTheme").as_deref(),
            Some("0x0")
        );
        let min_out = "    MinAnimate    REG_SZ    0\n";
        assert_eq!(
            parse_reg_query_value(min_out, "MinAnimate").as_deref(),
            Some("0")
        );

        // Relative-path open_file deduplicates "./photo.png" vs "photo.png"
        let rel_file = PathBuf::from(format!("rv_rel_nav_test_{}.png", std::process::id()));
        fs::write(&rel_file, b"png").unwrap();
        let mut rel_nav = FsDirectoryNavigator::new();
        let open_res = rel_nav.open_file(&rel_file);
        let matching_count = rel_nav
            .entries()
            .iter()
            .filter(|p| p.file_name() == rel_file.file_name())
            .count();
        let _ = fs::remove_file(&rel_file);
        open_res.unwrap();
        assert_eq!(matching_count, 1);
    }

    #[test]
    fn image_file_association_helpers_and_mock_shell_work_without_touching_os() {
        use shell::{
            image_mime_types_for_extensions, normalize_association_extensions,
            render_linux_desktop_entry, DEFAULT_APPS_SCRIPT,
        };

        let normalized = normalize_association_extensions(&[
            "PNG", ".jpg", " png ", "bad;ext", "../evil", "svg",
        ]);
        assert_eq!(normalized, vec![".png", ".jpg", ".svg"]);

        let all_supported = ImageFormatKind::supported_image_extensions();
        let norm_all = normalize_association_extensions(all_supported);
        assert_eq!(norm_all.len(), all_supported.len());
        assert!(norm_all.contains(&".png".to_string()));
        assert!(norm_all.contains(&".svg".to_string()));
        assert!(norm_all.contains(&".cr3".to_string()));
        assert!(!norm_all.contains(&".mp4".to_string()));

        let mimes = image_mime_types_for_extensions(all_supported);
        assert!(mimes.contains(&"image/png"));
        assert!(mimes.contains(&"image/jpeg"));
        assert!(mimes.contains(&"image/svg+xml"));
        assert!(mimes.contains(&"image/x-adobe-dng"));
        assert!(mimes.iter().all(|m| m.starts_with("image/")));

        let desktop = render_linux_desktop_entry(
            std::path::Path::new(r#"/opt/Rocket Viewer/rocketviewer"#),
            &["image/png", "image/jpeg"],
        );
        assert!(desktop.contains("Exec=\"/opt/Rocket Viewer/rocketviewer\" %f"));
        assert!(desktop.contains("MimeType=image/png;image/jpeg;"));

        let ps = DEFAULT_APPS_SCRIPT;
        assert!(ps.contains("ms-settings:defaultapps?registeredAppUser=RocketViewer"));
        assert!(ps.contains("'ms-settings:defaultapps'"));
        assert!(!ps.contains("HKCU:"));

        let mock = MockPlatformShell::new(false);
        mock.register_image_file_associations(&["png", "jpg"])
            .unwrap();
        assert_eq!(
            mock.recorded_calls(),
            vec!["register_image_associations:png,jpg"]
        );
    }
}
