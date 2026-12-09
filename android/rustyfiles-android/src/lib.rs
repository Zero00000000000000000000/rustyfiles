use std::{
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use slint::{ModelRc, VecModel};

slint::include_modules!();

fn initial_directory() -> PathBuf {
    std::env::var_os("EXTERNAL_STORAGE")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from).filter(|p| p.is_dir()))
        .unwrap_or_else(|| PathBuf::from("/"))
}

fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 { format!("{bytes} B") } else { format!("{value:.1} {}", UNITS[unit]) }
}

fn is_archive(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    [".zip", ".7z", ".rar", ".tar", ".tgz", ".gz", ".bz2", ".xz", ".zst", ".iso"]
        .iter().any(|ext| name.ends_with(ext))
}

fn rows_for(path: &Path, query: &str) -> anyhow::Result<Vec<FileRow>> {
    let mut rows = Vec::new();
    for item in fs::read_dir(path)? {
        let item = item?;
        let entry_path = item.path();
        let name = item.file_name().to_string_lossy().into_owned();
        if !query.is_empty() && !name.to_lowercase().contains(&query.to_lowercase()) {
            continue;
        }
        let metadata = item.metadata()?;
        let is_dir = metadata.is_dir();
        let modified = metadata.modified().ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| chrono::DateTime::<chrono::Utc>::from_timestamp(d.as_secs() as i64, 0)
                .map(|t| t.format("%d %b %Y").to_string()).unwrap_or_default())
            .unwrap_or_default();
        let details = if is_dir { format!("Folder  ·  {modified}") }
            else { format!("{}  ·  {modified}", format_size(metadata.len())) };
        let icon = if is_dir { "▰" } else if is_archive(&entry_path) { "▣" } else { "▤" };
        rows.push(FileRow {
            name: name.into(),
            details: details.into(),
            path: entry_path.to_string_lossy().to_string().into(),
            icon: icon.into(),
            is_dir,
        });
    }
    rows.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(rows)
}

fn refresh(window: &MainWindow, path: &Path) {
    match rows_for(path, &window.get_search_query()) {
        Ok(rows) => {
            let count = rows.len();
            window.set_entries(ModelRc::new(VecModel::from(rows)));
            window.set_current_path(path.to_string_lossy().to_string().into());
            window.set_status(format!("{count} items").into());
        }
        Err(error) => window.set_status(format!("Cannot read folder: {error}").into()),
    }
}

fn safe_child(parent: &Path, name: &str) -> anyhow::Result<PathBuf> {
    let name = name.trim();
    anyhow::ensure!(!name.is_empty() && name != "." && name != ".." && !name.contains('/') && !name.contains('\\'), "Invalid file name");
    Ok(parent.join(name))
}

fn checked_destination(source: &Path, destination: &Path) -> anyhow::Result<PathBuf> {
    anyhow::ensure!(fs::symlink_metadata(destination).is_err(), "Destination already exists");
    let source = fs::canonicalize(source)?;
    let parent = destination.parent()
        .ok_or_else(|| anyhow::anyhow!("Destination must have a parent folder"))?;
    anyhow::ensure!(!destination.starts_with(&source), "Cannot copy or move a folder into itself");
    fs::create_dir_all(parent)?;
    let parent = fs::canonicalize(parent)?;
    let name = destination.file_name()
        .ok_or_else(|| anyhow::anyhow!("Destination must have a file name"))?;
    let destination = parent.join(name);
    anyhow::ensure!(destination != source, "Source and destination are the same");
    if source.is_dir() {
        anyhow::ensure!(!destination.starts_with(&source), "Cannot copy or move a folder into itself");
    }
    Ok(destination)
}

fn copy_path(source: &Path, destination: &Path) -> anyhow::Result<()> {
    let metadata = fs::symlink_metadata(source)?;
    anyhow::ensure!(!metadata.file_type().is_symlink(), "Symbolic links are not copied");
    let destination = checked_destination(source, destination)?;
    if metadata.is_dir() {
        fs::create_dir(&destination)?;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            copy_path(&entry.path(), &destination.join(entry.file_name()))?;
        }
    } else {
        fs::copy(source, &destination)?;
    }
    Ok(())
}

fn move_path(source: &Path, destination: &Path) -> anyhow::Result<()> {
    let metadata = fs::symlink_metadata(source)?;
    anyhow::ensure!(!metadata.file_type().is_symlink(), "Symbolic links are not moved");
    let destination = checked_destination(source, destination)?;
    match fs::rename(source, &destination) {
        Ok(()) => Ok(()),
        Err(rename_error) => {
            if let Err(copy_error) = copy_path(source, &destination) {
                if destination.is_dir() {
                    let _ = fs::remove_dir_all(&destination);
                } else {
                    let _ = fs::remove_file(&destination);
                }
                return Err(anyhow::anyhow!("Move failed ({rename_error}); copy fallback failed ({copy_error})"));
            }
            if metadata.is_dir() {
                fs::remove_dir_all(source)?;
            } else {
                fs::remove_file(source)?;
            }
            Ok(())
        }
    }
}

fn start_app() -> anyhow::Result<()> {
    let window = MainWindow::new()?;
    let current = std::rc::Rc::new(std::cell::RefCell::new(initial_directory()));
    refresh(&window, &current.borrow());

    {
        let current = current.clone();
        let window_weak = window.as_weak();
        window.on_refresh(move || {
            if let Some(window) = window_weak.upgrade() { refresh(&window, &current.borrow()); }
        });
    }
    {
        let current = current.clone();
        let window_weak = window.as_weak();
        window.on_navigate(move |value| {
            let path = PathBuf::from(value.to_string());
            if path.is_dir() {
                *current.borrow_mut() = path;
                if let Some(window) = window_weak.upgrade() { refresh(&window, &current.borrow()); }
            } else if let Some(window) = window_weak.upgrade() {
                window.set_status("Folder does not exist or access was denied".into());
            }
        });
    }
    {
        let current = current.clone();
        let window_weak = window.as_weak();
        window.on_open_entry(move |value| {
            let path = PathBuf::from(value.to_string());
            if path.is_dir() {
                *current.borrow_mut() = path;
                if let Some(window) = window_weak.upgrade() { refresh(&window, &current.borrow()); }
            } else if is_archive(&path) {
                if let Some(window) = window_weak.upgrade() {
                    match rf_archive::list(&path) {
                        Ok(entries) => window.set_status(format!("Archive: {} entries. Use Extract to unpack it.", entries.len()).into()),
                        Err(error) => window.set_status(format!("Archive error: {error}").into()),
                    }
                }
            }
        });
    }
    {
        let current = current.clone();
        let window_weak = window.as_weak();
        window.on_go_up(move || {
            let parent = current.borrow().parent().map(Path::to_path_buf);
            if let Some(parent) = parent {
                *current.borrow_mut() = parent;
                if let Some(window) = window_weak.upgrade() { refresh(&window, &current.borrow()); }
            }
        });
    }
    {
        let current = current.clone();
        let window_weak = window.as_weak();
        window.on_create_folder(move |name| {
            if let Some(window) = window_weak.upgrade() {
                match safe_child(&current.borrow(), &name).and_then(|p| { anyhow::ensure!(!p.exists(), "Folder already exists"); fs::create_dir(p).map_err(Into::into) }) {
                    Ok(()) => refresh(&window, &current.borrow()),
                    Err(error) => window.set_status(format!("Create folder failed: {error}").into()),
                }
            }
        });
    }
    {
        let current = current.clone();
        let window_weak = window.as_weak();
        window.on_rename_entry(move |value, new_name| {
            if let Some(window) = window_weak.upgrade() {
                let source = PathBuf::from(value.to_string());
                let result = source.parent()
                    .ok_or_else(|| anyhow::anyhow!("Selected item has no parent"))
                    .and_then(|parent| safe_child(parent, &new_name))
                    .and_then(|destination| { anyhow::ensure!(!destination.exists(), "Destination already exists"); fs::rename(&source, destination).map_err(Into::into) });
                match result {
                    Ok(()) => refresh(&window, &current.borrow()),
                    Err(error) => window.set_status(format!("Rename failed: {error}").into()),
                }
            }
        });
    }
    {
        let current = current.clone();
        let window_weak = window.as_weak();
        window.on_copy_entry(move |value, destination| {
            if let Some(window) = window_weak.upgrade() {
                let source = PathBuf::from(value.to_string());
                let destination = PathBuf::from(destination.to_string());
                match copy_path(&source, &destination) {
                    Ok(()) => refresh(&window, &current.borrow()),
                    Err(error) => window.set_status(format!("Copy failed: {error}").into()),
                }
            }
        });
    }
    {
        let current = current.clone();
        let window_weak = window.as_weak();
        window.on_move_entry(move |value, destination| {
            if let Some(window) = window_weak.upgrade() {
                let source = PathBuf::from(value.to_string());
                let destination = PathBuf::from(destination.to_string());
                match move_path(&source, &destination) {
                    Ok(()) => refresh(&window, &current.borrow()),
                    Err(error) => window.set_status(format!("Move failed: {error}").into()),
                }
            }
        });
    }
    {
        let current = current.clone();
        let window_weak = window.as_weak();
        window.on_delete_entry(move |value| {
            if let Some(window) = window_weak.upgrade() {
                let path = PathBuf::from(value.to_string());
                let result = if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
                match result {
                    Ok(()) => refresh(&window, &current.borrow()),
                    Err(error) => window.set_status(format!("Delete failed: {error}").into()),
                }
            }
        });
    }
    {
        let window_weak = window.as_weak();
        window.on_extract(move |value| {
            if let Some(window) = window_weak.upgrade() {
                let archive = PathBuf::from(value.to_string());
                let Some(parent) = archive.parent() else {
                    window.set_status("Archive has no parent folder".into());
                    return;
                };
                let destination = parent.join(archive.file_stem().unwrap_or_default());
                let mut progress = |_p: rf_archive::Progress| {};
                match rf_archive::extract_with(&archive, &destination, &rf_archive::Options::default(), &mut progress, &|| false) {
                    Ok(stats) => window.set_status(format!("Extracted {} files ({} bytes)", stats.files, stats.bytes).into()),
                    Err(error) => window.set_status(format!("Extraction failed: {error}").into()),
                }
            }
        });
    }
    {
        let current = current.clone();
        let window_weak = window.as_weak();
        window.on_search(move |_| {
            if let Some(window) = window_weak.upgrade() { refresh(&window, &current.borrow()); }
        });
    }
    window.run()?;
    Ok(())
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub fn android_main(app: slint::android::AndroidApp) {
    if let Err(error) = slint::android::init(app) {
        eprintln!("RustyFiles Android platform initialization failed: {error}");
        return;
    }
    if let Err(error) = start_app() {
        eprintln!("RustyFiles Android failed: {error}");
    }
}

#[cfg(not(target_os = "android"))]
pub fn run() -> anyhow::Result<()> {
    start_app()
}
