//! Visor de directorios de ejemplo (maqueta): una ventana normal con eframe que
//! reutiliza el tema, las fuentes y los iconos del shell. No es aún un gestor de
//! archivos: solo lista, ordena, filtra y navega. Ver `docs/FILES.md`.
//!
//! Vive tras la feature `previewer` porque comparte `eframe` con el previewer;
//! no liga el socket de control, no reclama D-Bus y no ejecuta nada.

use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use chrono::{DateTime, Local};
use dinamic_ui::{config, gfx, theme::Palette};
use egui_phosphor::regular as ic;

fn main() -> Result<(), eframe::Error> {
    config::init();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([980.0, 620.0])
            .with_title("Dinamic UI — Archivos"),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "dinamic-ui-files",
        options,
        Box::new(|cc| {
            gfx::install_fonts(&cc.egui_ctx);
            Ok(Box::new(Files::new()))
        }),
    )
}

/// Traslada `Palette` (tokens del esquema base16) a los visuales de egui.
/// Sin colores fijos: `just lint-colors` lo comprueba.
fn apply_theme(ctx: &egui::Context) {
    let p = Palette::load();
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = p.bg;
    visuals.window_fill = p.card_fill;
    visuals.faint_bg_color = p.inset;
    visuals.extreme_bg_color = p.bg;
    visuals.override_text_color = Some(p.text);
    visuals.weak_text_color = Some(p.muted);
    visuals.hyperlink_color = p.info;
    visuals.widgets.noninteractive.bg_fill = p.bg;
    visuals.widgets.noninteractive.bg_stroke.color = p.border;
    visuals.widgets.noninteractive.fg_stroke.color = p.muted;
    visuals.widgets.inactive.bg_fill = p.badge;
    visuals.widgets.inactive.bg_stroke.color = p.border;
    visuals.widgets.inactive.fg_stroke.color = p.text;
    visuals.widgets.hovered.bg_fill = p.hover;
    visuals.widgets.hovered.bg_stroke.color = p.accent;
    visuals.widgets.hovered.fg_stroke.color = p.text_hi;
    visuals.widgets.active.bg_fill = p.pressed;
    visuals.widgets.active.bg_stroke.color = p.accent;
    visuals.widgets.active.fg_stroke.color = p.text_hi;
    visuals.selection.bg_fill = p.selection;
    visuals.selection.stroke.color = p.accent;
    ctx.set_visuals(visuals);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Dir,
    Link,
    File,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sort {
    Name,
    Size,
    Modified,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    name: String,
    path: PathBuf,
    kind: Kind,
    size: u64,
    modified: Option<SystemTime>,
}

/// `DirEntry::metadata` no sigue enlaces: un symlink se marca como tal y no se
/// cuenta como directorio. Los errores de entrada se omiten (mejor mostrar el
/// resto que fallar por un archivo inaccesible).
fn read_entries(dir: &Path) -> std::io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for item in fs::read_dir(dir)? {
        let Ok(item) = item else { continue };
        let Ok(name) = item.file_name().into_string() else {
            continue;
        };
        let path = item.path();
        let meta = item.metadata().ok();
        let (kind, size, modified) = match &meta {
            Some(m) => {
                let kind = if m.file_type().is_symlink() {
                    Kind::Link
                } else if m.is_dir() {
                    Kind::Dir
                } else {
                    Kind::File
                };
                let size = if kind == Kind::Dir { 0 } else { m.len() };
                (kind, size, m.modified().ok())
            }
            None => (Kind::File, 0, None),
        };
        entries.push(Entry {
            name,
            path,
            kind,
            size,
            modified,
        });
    }
    Ok(entries)
}

/// Directorios primero; después el criterio elegido; nombre como desempate.
fn sort_entries(entries: &mut [Entry], sort: Sort) {
    entries.sort_by(|a, b| {
        let dirs = (a.kind == Kind::Dir).cmp(&(b.kind == Kind::Dir)).reverse();
        let by = match sort {
            Sort::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            Sort::Size => b.size.cmp(&a.size),
            Sort::Modified => b.modified.cmp(&a.modified),
        };
        dirs.then(by).then_with(|| a.name.cmp(&b.name))
    });
}

fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut n = bytes as f64;
    let mut i = 0;
    while n >= 1024.0 && i + 1 < UNITS.len() {
        n /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n:.0} {}", UNITS[i])
    } else {
        format!("{n:.1} {}", UNITS[i])
    }
}

fn format_time(time: Option<SystemTime>) -> String {
    time.map(|t| {
        DateTime::<Local>::from(t)
            .format("%Y-%m-%d %H:%M")
            .to_string()
    })
    .unwrap_or_else(|| "—".to_string())
}

fn icon_for(entry: &Entry) -> &'static str {
    match entry.kind {
        Kind::Dir => ic::FOLDER,
        Kind::Link => ic::LINK,
        Kind::File => match entry
            .name
            .rsplit_once('.')
            .map(|(_, ext)| ext.to_ascii_lowercase())
            .as_deref()
        {
            Some("rs" | "toml" | "py" | "js" | "json" | "sh" | "lua") => ic::FILE_CODE,
            Some("png" | "jpg" | "jpeg" | "webp" | "svg" | "gif") => ic::FILE_IMAGE,
            Some("txt" | "md" | "log" | "csv") => ic::FILE_TEXT,
            _ => ic::FILE,
        },
    }
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

struct Files {
    dir: PathBuf,
    entries: Vec<Entry>,
    filter: String,
    path_edit: String,
    sort: Sort,
    selected: Option<String>,
    status: String,
}

impl Files {
    fn new() -> Self {
        let mut this = Self {
            dir: home_dir(),
            entries: Vec::new(),
            filter: String::new(),
            path_edit: String::new(),
            sort: Sort::Name,
            selected: None,
            status: String::new(),
        };
        this.refresh();
        this
    }

    fn refresh(&mut self) {
        self.path_edit = self.dir.to_string_lossy().into_owned();
        match read_entries(&self.dir) {
            Ok(mut entries) => {
                sort_entries(&mut entries, self.sort);
                let n = entries.len();
                self.entries = entries;
                self.status = format!("{n} elementos en {}", self.dir.display());
            }
            Err(e) => {
                self.entries.clear();
                self.status = format!("No se pudo leer {}: {e}", self.dir.display());
            }
        }
        let still_there = self
            .selected
            .as_deref()
            .is_some_and(|name| self.entries.iter().any(|e| e.name == name));
        if !still_there {
            self.selected = None;
        }
    }

    fn enter(&mut self, path: &Path) {
        if path.is_dir() {
            self.dir = path.to_path_buf();
            self.refresh();
        } else {
            self.status = format!("No es un directorio: {}", path.display());
        }
    }

    fn go_up(&mut self) {
        if let Some(parent) = self.dir.parent() {
            self.dir = parent.to_path_buf();
            self.refresh();
        }
    }

    /// Acepta rutas absolutas, `~` y relativas al directorio actual.
    fn jump(&mut self) {
        let raw = self.path_edit.trim();
        let path = if let Some(rest) = raw.strip_prefix('~') {
            home_dir().join(rest.trim_start_matches('/'))
        } else {
            let p = PathBuf::from(raw);
            if p.is_absolute() {
                p
            } else {
                self.dir.join(p)
            }
        };
        self.enter(&path);
    }

    fn filtered(&self) -> impl Iterator<Item = &Entry> + '_ {
        let needle = self.filter.trim().to_lowercase();
        self.entries
            .iter()
            .filter(move |e| needle.is_empty() || e.name.to_lowercase().contains(&needle))
    }

    fn handle_keys(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.filter.clear();
        }
    }
}

impl eframe::App for Files {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        apply_theme(&ctx);
        self.handle_keys(&ctx);
        let p = Palette::load();

        egui::Panel::top("files-toolbar").show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.button(format!("{} Subir", ic::ARROW_LEFT)).clicked() {
                    self.go_up();
                }
                if ui.button(format!("{} Inicio", ic::HOUSE)).clicked() {
                    self.enter(&home_dir());
                }
                let path = ui.add(
                    egui::TextEdit::singleline(&mut self.path_edit).desired_width(f32::INFINITY),
                );
                if path.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    self.jump();
                }
            });
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.filter)
                        .hint_text("Filtrar…")
                        .desired_width(180.0),
                );
                for (value, label) in [
                    (Sort::Name, "Nombre"),
                    (Sort::Size, "Tamaño"),
                    (Sort::Modified, "Fecha"),
                ] {
                    if ui.selectable_label(self.sort == value, label).clicked()
                        && self.sort != value
                    {
                        self.sort = value;
                        sort_entries(&mut self.entries, self.sort);
                    }
                }
            });
        });

        egui::Panel::bottom("files-status").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(&self.status).color(p.muted).size(12.0));
                if let Some(name) = &self.selected {
                    ui.label(
                        egui::RichText::new(format!("seleccionado: {name}"))
                            .color(p.accent)
                            .size(12.0),
                    );
                }
            });
        });

        egui::CentralPanel::default().show(ui, |ui| {
            // Clones: necesitamos `&mut self` al navegar dentro del bucle.
            let visible: Vec<Entry> = self.filtered().cloned().collect();
            egui::ScrollArea::vertical().show(ui, |ui| {
                egui::Grid::new("files-entries")
                    .num_columns(3)
                    .spacing([12.0, 2.0])
                    .striped(true)
                    .show(ui, |ui| {
                        for entry in visible {
                            let selected = self.selected.as_deref() == Some(entry.name.as_str());
                            let resp = ui.selectable_label(
                                selected,
                                egui::RichText::new(format!(
                                    "{}  {}",
                                    icon_for(&entry),
                                    entry.name
                                )),
                            );
                            if resp.clicked() {
                                self.selected = Some(entry.name.clone());
                            }
                            if resp.double_clicked() {
                                match entry.kind {
                                    Kind::Dir => self.enter(&entry.path),
                                    Kind::Link | Kind::File => {
                                        self.status =
                                            format!("Vista previa no implementada: {}", entry.name);
                                    }
                                }
                            }
                            let size = if entry.kind == Kind::Dir {
                                "—".to_string()
                            } else {
                                human_size(entry.size)
                            };
                            ui.label(egui::RichText::new(size).color(p.muted).size(12.0));
                            ui.label(
                                egui::RichText::new(format_time(entry.modified))
                                    .color(p.muted)
                                    .size(12.0),
                            );
                            ui.end_row();
                        }
                    });
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, kind: Kind, size: u64) -> Entry {
        Entry {
            name: name.to_string(),
            path: PathBuf::from(name),
            kind,
            size,
            modified: None,
        }
    }

    #[test]
    fn dirs_first_then_name_case_insensitive() {
        let mut entries = vec![
            entry("b.txt", Kind::File, 10),
            entry("zeta", Kind::Dir, 0),
            entry("a.txt", Kind::File, 20),
            entry("Alpha", Kind::Dir, 0),
        ];
        sort_entries(&mut entries, Sort::Name);
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Alpha", "zeta", "a.txt", "b.txt"]);
    }

    #[test]
    fn size_and_modified_sort() {
        let t0 = SystemTime::UNIX_EPOCH;
        let mut entries = vec![
            Entry {
                modified: Some(t0),
                ..entry("old.txt", Kind::File, 10)
            },
            Entry {
                modified: Some(t0 + std::time::Duration::from_secs(60)),
                ..entry("new.txt", Kind::File, 20)
            },
            entry("big.txt", Kind::File, 99),
        ];
        sort_entries(&mut entries, Sort::Size);
        assert_eq!(entries[0].name, "big.txt");
        sort_entries(&mut entries, Sort::Modified);
        assert_eq!(entries[0].name, "new.txt");
    }

    #[test]
    fn human_size_uses_binary_units() {
        assert_eq!(human_size(0), "0 B");
        assert_eq!(human_size(1024), "1.0 KiB");
        assert_eq!(human_size(1536), "1.5 KiB");
        assert_eq!(human_size(1024 * 1024), "1.0 MiB");
    }

    #[test]
    fn filter_is_case_insensitive() {
        let files = Files {
            dir: PathBuf::from("/"),
            entries: vec![
                entry("README.md", Kind::File, 1),
                entry("notes.txt", Kind::File, 2),
            ],
            filter: "read".to_string(),
            path_edit: String::new(),
            sort: Sort::Name,
            selected: None,
            status: String::new(),
        };
        let names: Vec<&str> = files.filtered().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["README.md"]);
    }
}
