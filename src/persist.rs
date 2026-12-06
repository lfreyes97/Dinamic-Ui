//! Persistencia de los ajustes en vivo en `config.toml`, conservando los comentarios del usuario.
//!
//! Contrato: la UI anota los cambios (`clave=valor`, las mismas claves de `--tune`) y `main.rs`
//! ejecuta el guardado. `apply_edits` solo transforma texto; `save_to` es lo único que escribe.
//!
//! - Solo se guardan las claves de [`KEYS`]. Lo que no es configuración (`workspaces.layout`) o
//!   no tiene sitio en el TOML queda fuera.
//! - El resultado se valida con el mismo `Config` que lee el shell antes de devolverse; si no
//!   parsea, no se escribe nada.
//! - Un archivo que no es TOML válido se rechaza: nunca se pisa.

use std::{fs, io, path::Path};

use toml_edit::{DocumentMut, Item, Table, Value};

/// Tipo del valor de una clave.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Int,
    Bool,
    Str,
    /// Tamaño de franja: `154` (entero, píxeles) o `0.20` (decimal, fracción de pantalla).
    Size,
}

/// Claves de `--tune` que se pueden guardar: `tabla.campo` del TOML y tipo del valor.
const KEYS: &[(&str, Kind)] = &[
    ("taskbar.side", Kind::Str),
    ("taskbar.size", Kind::Int),
    ("taskbar.autohide", Kind::Bool),
    ("taskbar.enabled", Kind::Bool),
    ("taskbar.tools", Kind::Bool),
    ("taskbar.align", Kind::Str),
    ("topbar.height", Kind::Int),
    ("topbar.enabled", Kind::Bool),
    ("bar.max_state", Kind::Str),
    ("sizes.bar_h", Kind::Int),
    ("sizes.panel_h", Kind::Int),
    ("sizes.island_w", Kind::Int),
    ("sizes.bar_w", Kind::Int),
    ("notifications.ttl_secs", Kind::Int),
    ("theme.scheme", Kind::Str),
    ("theme.contrast_correction", Kind::Bool),
    ("theme.accent", Kind::Str),
    ("switcher.style", Kind::Str),
    ("overview.strip_h_side", Kind::Str),
    ("overview.strip_v_side", Kind::Str),
    ("overview.strip_h_height", Kind::Size),
    ("overview.strip_v_width", Kind::Size),
    ("workspaces.count", Kind::Int),
    ("overview.previews", Kind::Bool),
];

/// Contenido de un `config.toml` nuevo: solo lo que se guarde, nada más.
/// No se parte de `config.example.toml`: trae valores activos (dock, tema…) que el usuario
/// no ha tocado y cambiarían su sesión sin avisar.
pub const NEW_FILE_HEADER: &str = "\
# Guardado desde el panel de configuración de dinamic-ui.
# Solo contiene los valores que cambiaste; el resto usa los valores por defecto.
# Plantilla completa y comentada: config.example.toml del repositorio.

";

/// Variables de entorno que mandan sobre el archivo al cargar (`config::reload`).
const ENV_OVERRIDES: &[&str] = &[
    "DINAMIC_UI_BAR_H",
    "DINAMIC_UI_PANEL_H",
    "DINAMIC_UI_THEME",
    "DINAMIC_UI_SWITCHER_STYLE",
    "DINAMIC_UI_SWITCHER_ANIMATION",
];

/// ¿Se puede guardar esta clave de `--tune`?
pub fn is_persistable(key: &str) -> bool {
    kind_of(key).is_some()
}

fn kind_of(key: &str) -> Option<Kind> {
    KEYS.iter().find(|(k, _)| *k == key).map(|(_, kind)| *kind)
}

/// Variables de entorno activas que taparían lo guardado la próxima vez que se cargue la
/// configuración. `is_set` consulta el entorno (se inyecta para poder probarlo).
pub fn env_overrides(is_set: impl Fn(&str) -> bool) -> Vec<&'static str> {
    ENV_OVERRIDES
        .iter()
        .copied()
        .filter(|name| is_set(name))
        .collect()
}

fn parse_bool(value: &str) -> Option<bool> {
    match value {
        "on" | "true" | "1" => Some(true),
        "off" | "false" | "0" => Some(false),
        _ => None,
    }
}

fn to_value(key: &str, kind: Kind, raw: &str) -> Result<Value, String> {
    match kind {
        Kind::Int => raw
            .parse::<i64>()
            .map(Value::from)
            .map_err(|_| format!("{key}: «{raw}» no es un número")),
        Kind::Bool => parse_bool(raw)
            .map(Value::from)
            .ok_or_else(|| format!("{key}: «{raw}» no es on/off")),
        Kind::Str => Ok(Value::from(raw)),
        // El punto decide el tipo, como en el TOML (`StripSize` es `untagged`).
        Kind::Size if raw.contains('.') => raw
            .parse::<f64>()
            .map(Value::from)
            .map_err(|_| format!("{key}: «{raw}» no es una fracción")),
        Kind::Size => raw
            .parse::<i64>()
            .map(Value::from)
            .map_err(|_| format!("{key}: «{raw}» no son píxeles")),
    }
}

/// Sustituye el valor conservando los comentarios que lo acompañan en la línea.
fn set_keep_decor(table: &mut Table, field: &str, mut new: Value) {
    if let Some(Item::Value(old)) = table.get_mut(field) {
        *new.decor_mut() = old.decor().clone();
        *old = new;
    } else {
        table.insert(field, Item::Value(new));
    }
}

/// Aplica los cambios `(clave, valor)` a `text` y devuelve el nuevo contenido.
///
/// `theme.accent=default` borra la clave (vuelve al acento por defecto), y escribir
/// `theme.scheme` quita el alias antiguo `theme.name`, que si no seguiría mandando.
pub fn apply_edits(text: &str, edits: &[(String, String)]) -> Result<String, String> {
    let mut doc: DocumentMut = text
        .parse()
        .map_err(|e| format!("config.toml no es TOML válido, no se toca: {e}"))?;
    for (key, raw) in edits {
        let kind = kind_of(key).ok_or_else(|| format!("{key}: no se puede guardar"))?;
        let (table_name, field) = key
            .split_once('.')
            .ok_or_else(|| format!("{key}: clave sin sección"))?;
        let table = doc
            .entry(table_name)
            .or_insert(Item::Table(Table::new()))
            .as_table_mut()
            .ok_or_else(|| format!("[{table_name}] no es una tabla; edítalo a mano"))?;
        if key == "theme.accent" && raw == "default" {
            table.remove(field);
            continue;
        }
        set_keep_decor(table, field, to_value(key, kind, raw)?);
        if key == "theme.scheme" {
            table.remove("name");
        }
    }
    let out = doc.to_string();
    toml::from_str::<crate::config::Config>(&out)
        .map_err(|e| format!("el resultado no sería una configuración válida: {e}"))?;
    Ok(out)
}

/// Guarda los cambios en `path`: lee el archivo (o crea uno con [`NEW_FILE_HEADER`] si no existe),
/// aplica los cambios, deja la versión anterior en `<archivo>.bak` y escribe de forma atómica
/// (temporal + `rename`). Si algo falla, el archivo original queda intacto.
pub fn save_to(path: &Path, edits: &[(String, String)]) -> Result<(), String> {
    if edits.is_empty() {
        return Err("no hay cambios que guardar".to_string());
    }
    let existing = match fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    // Un archivo nuevo parte de vacío y se le antepone el encabezado: si fuera el texto base,
    // `toml_edit` dejaría esos comentarios detrás de las tablas nuevas.
    let out = match existing.as_deref() {
        Some(text) => apply_edits(text, edits)?,
        None => format!("{NEW_FILE_HEADER}{}", apply_edits("", edits)?),
    };
    let io_err = |e: io::Error| format!("{}: {e}", path.display());
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(io_err)?;
    }
    if existing.is_some() {
        fs::copy(path, path.with_extension("toml.bak")).map_err(io_err)?;
    }
    let tmp = path.with_extension("toml.tmp");
    fs::write(&tmp, out).map_err(io_err)?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        io_err(e)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("dinamic-ui-persist-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn save_creates_the_file_with_the_header_and_only_the_changes() {
        let dir = scratch("new");
        let path = dir.join("sub").join("config.toml");
        save_to(&path, &edit("sizes.bar_h", "40")).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("# Guardado desde el panel"), "{text}");
        assert!(
            text.contains("[sizes]") && text.contains("bar_h = 40"),
            "{text}"
        );
        assert!(
            !path.with_extension("toml.bak").exists(),
            "no había nada que respaldar"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_keeps_comments_and_leaves_a_backup() {
        let dir = scratch("edit");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let original = "# mío\n[sizes]\nbar_h = 32 # alto\n";
        fs::write(&path, original).unwrap();
        save_to(&path, &edit("sizes.bar_h", "44")).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "# mío\n[sizes]\nbar_h = 44 # alto\n"
        );
        assert_eq!(
            fs::read_to_string(path.with_extension("toml.bak")).unwrap(),
            original
        );
        assert!(!path.with_extension("toml.tmp").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_never_touches_a_broken_file_or_an_empty_request() {
        let dir = scratch("broken");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        fs::write(&path, "[sizes\nbar_h =").unwrap();
        assert!(save_to(&path, &edit("sizes.bar_h", "40")).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "[sizes\nbar_h =");
        assert!(!path.with_extension("toml.bak").exists());
        assert!(save_to(&path, &[]).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    fn edit(key: &str, value: &str) -> Vec<(String, String)> {
        vec![(key.to_string(), value.to_string())]
    }

    #[test]
    fn keeps_comments_and_inline_comments() {
        let text = "# mi config\n[sizes]\nbar_h = 32 # 24..48\npanel_h = 360\n";
        let out = apply_edits(text, &edit("sizes.bar_h", "40")).unwrap();
        assert_eq!(
            out,
            "# mi config\n[sizes]\nbar_h = 40 # 24..48\npanel_h = 360\n"
        );
    }

    #[test]
    fn creates_missing_table_and_key() {
        let out = apply_edits("", &edit("taskbar.autohide", "on")).unwrap();
        assert!(out.contains("[taskbar]"), "{out}");
        assert!(out.contains("autohide = true"), "{out}");
        let out = apply_edits("[taskbar]\nsize = 48\n", &edit("taskbar.side", "top")).unwrap();
        assert!(
            out.contains("size = 48") && out.contains("side = \"top\""),
            "{out}"
        );
    }

    #[test]
    fn default_accent_removes_the_key() {
        let text = "[theme]\nscheme = \"bathory\"\naccent = \"base0A\" # acento\n";
        let out = apply_edits(text, &edit("theme.accent", "default")).unwrap();
        assert!(!out.contains("accent"), "{out}");
        assert!(out.contains("scheme = \"bathory\""), "{out}");
        // Sin la clave tampoco falla.
        apply_edits("", &edit("theme.accent", "default")).unwrap();
    }

    #[test]
    fn scheme_drops_the_legacy_name_alias() {
        let text = "[theme]\nname = \"venom\"\n";
        let out = apply_edits(text, &edit("theme.scheme", "black-metal-bathory")).unwrap();
        assert!(!out.contains("name"), "{out}");
        assert!(out.contains("black-metal-bathory"), "{out}");
    }

    #[test]
    fn applies_several_edits_in_order() {
        let edits = vec![
            ("sizes.bar_h".to_string(), "36".to_string()),
            ("sizes.bar_h".to_string(), "40".to_string()),
            ("topbar.enabled".to_string(), "off".to_string()),
        ];
        let out = apply_edits("", &edits).unwrap();
        assert!(
            out.contains("bar_h = 40") && !out.contains("bar_h = 36"),
            "{out}"
        );
        assert!(out.contains("enabled = false"), "{out}");
    }

    #[test]
    fn rejects_what_it_cannot_save_safely() {
        assert!(apply_edits("", &edit("workspaces.layout", "master")).is_err());
        assert!(apply_edits("", &edit("taskbar.size", "ancho")).is_err());
        assert!(apply_edits("", &edit("taskbar.autohide", "quizá")).is_err());
        // Valor que el shell no entendería: no se escribe.
        assert!(apply_edits("", &edit("taskbar.side", "diagonal")).is_err());
        // Un archivo roto nunca se pisa.
        assert!(apply_edits("[sizes\nbar_h =", &edit("sizes.bar_h", "40")).is_err());
        // Tabla en línea: no se reescribe a ciegas.
        assert!(apply_edits("sizes = { bar_h = 32 }\n", &edit("sizes.bar_h", "40")).is_err());
    }

    #[test]
    fn every_persistable_key_is_written_under_its_table() {
        // Un valor válido por tipo en cada clave: `apply_edits` ya lo valida con `Config`.
        // Ojo: `Config` ignora campos desconocidos, así que esto no prueba que el campo exista;
        // las claves de `KEYS` salen de las de `apply_tune` y de los campos de `config.rs`.
        let sample = |key: &str, kind: Kind| match (key, kind) {
            ("taskbar.side", _) => "bottom",
            ("taskbar.align", _) => "center",
            ("bar.max_state", _) => "panel",
            ("theme.accent", _) => "base0B",
            ("theme.scheme", _) => "black-metal",
            ("switcher.style", _) => "cards",
            ("overview.strip_h_side", _) => "top",
            ("overview.strip_v_side", _) => "right",
            (_, Kind::Int) => "40",
            (_, Kind::Size) => "0.20",
            (_, Kind::Bool) => "on",
            _ => "x",
        };
        for (key, kind) in KEYS {
            let out = apply_edits("", &edit(key, sample(key, *kind))).unwrap();
            let cfg: toml::Table = toml::from_str(&out).unwrap();
            let (table, field) = key.split_once('.').unwrap();
            assert!(cfg[table].as_table().unwrap().contains_key(field), "{key}");
        }
    }

    #[test]
    fn strip_sizes_keep_their_type_in_the_toml() {
        let out = apply_edits("", &edit("overview.strip_h_height", "0.25")).unwrap();
        assert!(out.contains("strip_h_height = 0.25"), "{out}");
        let out = apply_edits("", &edit("overview.strip_v_width", "164")).unwrap();
        assert!(out.contains("strip_v_width = 164"), "{out}");
        assert!(apply_edits("", &edit("overview.strip_v_width", "ancho")).is_err());
    }

    #[test]
    fn env_overrides_lists_only_the_set_ones() {
        let set = |name: &str| name == "DINAMIC_UI_BAR_H" || name == "DINAMIC_UI_THEME";
        assert_eq!(
            env_overrides(set),
            vec!["DINAMIC_UI_BAR_H", "DINAMIC_UI_THEME"]
        );
        assert!(env_overrides(|_| false).is_empty());
    }

    #[test]
    fn persistable_keys_exclude_hyprland_actions() {
        assert!(is_persistable("sizes.bar_h"));
        assert!(!is_persistable("workspaces.layout"));
        assert!(!is_persistable("config.save"));
    }
}
