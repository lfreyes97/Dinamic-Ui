//! Miniaturas reales de ventana para los overviews (feature `previews`).
//!
//! Cada ventana se captura con `grim -T <stableId>` (captura de toplevel por
//! `ext-image-copy-capture`) y se reduce a [`PREVIEW_W`] de ancho. `hyprctl -j clients` da el
//! `stableId` de cada `address`. Funciona también con ventanas de otros workspaces.
//!
//! Capturar y reducir una ventana de 1080p cuesta ~45 ms, así que lo hace un hilo propio (como
//! `thumbs` o `sysinfo`): la UI pide con [`Previews::request`] y recoge con [`Previews::drain`];
//! nunca ejecuta nada. Sin `grim` el módulo se apaga solo y la UI sigue con los rectángulos
//! esquemáticos.
//!
//! **Privacidad:** captura el contenido de las ventanas, también el de workspaces ocultos. Solo
//! se pide con el overview abierto y `[overview] previews = false` lo desactiva.

use std::{
    collections::{HashMap, HashSet},
    io::Read,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Sender},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

use image::{imageops::FilterType, RgbImage};

/// Ancho máximo de una miniatura (el alto sale del aspecto de la ventana).
pub const PREVIEW_W: u32 = 384;
/// Tiempo máximo de una captura antes de abandonarla.
const GRIM_TIMEOUT: Duration = Duration::from_secs(4);

/// Miniatura lista: RGBA de `width × height`.
pub struct Preview {
    pub address: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Default)]
pub struct Previews {
    tx: Option<Sender<String>>,
    ready: Arc<Mutex<Vec<Preview>>>,
    revision: Arc<AtomicU64>,
    /// `grim` no existe o no puede capturar: no se vuelve a intentar.
    unavailable: Arc<AtomicBool>,
    /// Ventanas en cola o en captura, para no apilar pedidos repetidos.
    pending: Arc<Mutex<HashSet<String>>>,
    last_request: HashMap<String, Instant>,
}

impl Previews {
    /// Pide la miniatura de la ventana `address` si la última pedida es más vieja que `max_age`
    /// y no hay otra en curso. El hilo se crea al primer pedido.
    pub fn request(&mut self, address: &str, max_age: Duration) {
        if self.unavailable.load(Ordering::Acquire) {
            return;
        }
        if self
            .last_request
            .get(address)
            .is_some_and(|t| t.elapsed() < max_age)
        {
            return;
        }
        match self.pending.lock() {
            Ok(mut pending) => {
                if !pending.insert(address.to_string()) {
                    return;
                }
            }
            Err(_) => return,
        }
        self.last_request
            .insert(address.to_string(), Instant::now());
        let tx = self.tx.get_or_insert_with(|| {
            let (tx, rx) = mpsc::channel::<String>();
            let (ready, revision) = (Arc::clone(&self.ready), Arc::clone(&self.revision));
            let (unavailable, pending) = (Arc::clone(&self.unavailable), Arc::clone(&self.pending));
            let spawned = thread::Builder::new()
                .name("dinamic-ui-previews".into())
                .spawn(move || worker(rx, ready, revision, unavailable, pending));
            if let Err(e) = spawned {
                eprintln!("[dinamic-ui] hilo de previews: {e}");
            }
            tx
        });
        let _ = tx.send(address.to_string());
    }

    /// Miniaturas terminadas desde la última llamada.
    pub fn drain(&self) -> Vec<Preview> {
        self.ready
            .lock()
            .map(|mut ready| std::mem::take(&mut *ready))
            .unwrap_or_default()
    }

    /// Cambia cada vez que termina una miniatura (para repintar).
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }
}

fn worker(
    rx: mpsc::Receiver<String>,
    ready: Arc<Mutex<Vec<Preview>>>,
    revision: Arc<AtomicU64>,
    unavailable: Arc<AtomicBool>,
    pending: Arc<Mutex<HashSet<String>>>,
) {
    while let Ok(first) = rx.recv() {
        // Tanda: todo lo pedido hasta ahora comparte una sola consulta de `stableId`.
        let mut batch = vec![first];
        batch.extend(rx.try_iter());
        let ids = read_stable_ids();
        for address in batch {
            let captured = if unavailable.load(Ordering::Acquire) {
                None
            } else {
                ids.get(&address)
                    .filter(|id| valid_identifier(id))
                    .and_then(|id| capture(id, &unavailable))
            };
            if let Ok(mut pending) = pending.lock() {
                pending.remove(&address);
            }
            if let Some((width, height, rgba)) = captured {
                if let Ok(mut ready) = ready.lock() {
                    ready.push(Preview {
                        address,
                        width,
                        height,
                        rgba,
                    });
                    revision.fetch_add(1, Ordering::Release);
                }
            }
        }
    }
}

/// `address → stableId` de las ventanas actuales (`hyprctl -j clients`).
fn read_stable_ids() -> HashMap<String, String> {
    Command::new("hyprctl")
        .args(["-j", "clients"])
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| parse_stable_ids(&String::from_utf8_lossy(&out.stdout)))
        .unwrap_or_default()
}

/// Extrae `address → stableId` de la respuesta de `hyprctl -j clients`, sin las ventanas sin
/// mapear.
pub fn parse_stable_ids(json: &str) -> HashMap<String, String> {
    let Ok(serde_json::Value::Array(items)) = serde_json::from_str(json) else {
        return HashMap::new();
    };
    items
        .iter()
        .filter(|item| item["mapped"].as_bool().unwrap_or(true))
        .filter_map(|item| {
            let address = item["address"].as_str()?;
            let stable = item["stableId"].as_str()?;
            (!address.is_empty() && !stable.is_empty())
                .then(|| (address.to_string(), stable.to_string()))
        })
        .collect()
}

/// El identificador va como argumento de `grim`: solo caracteres alfanuméricos, para que nunca
/// se lea como una opción (`-…`).
pub fn valid_identifier(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Captura una ventana con `grim -T`, en PPM por stdout, y la reduce. `None` si falla; si
/// `grim` no existe, apaga el módulo.
fn capture(identifier: &str, unavailable: &AtomicBool) -> Option<(u32, u32, Vec<u8>)> {
    let mut child = match Command::new("grim")
        .args(["-T", identifier, "-t", "ppm", "-"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(e) => {
            if e.kind() == std::io::ErrorKind::NotFound {
                eprintln!("[dinamic-ui] previews: `grim` no está instalado; se usan rectángulos");
                unavailable.store(true, Ordering::Release);
            }
            return None;
        }
    };
    let mut stdout = child.stdout.take()?;
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        let _ = tx.send(buf);
    });
    let Ok(buf) = rx.recv_timeout(GRIM_TIMEOUT) else {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    let status = child.wait().ok()?;
    if !status.success() {
        return None;
    }
    let (w, h, rgb) = parse_ppm(&buf)?;
    to_preview(w, h, rgb, PREVIEW_W)
}

/// Lee un PPM binario (`P6`, 8 bits): ancho, alto y los píxeles RGB.
pub fn parse_ppm(data: &[u8]) -> Option<(u32, u32, &[u8])> {
    let mut pos = 0;
    let mut token = |data: &[u8]| -> Option<String> {
        loop {
            while data.get(pos)?.is_ascii_whitespace() {
                pos += 1;
            }
            if data[pos] == b'#' {
                while *data.get(pos)? != b'\n' {
                    pos += 1;
                }
            } else {
                break;
            }
        }
        let start = pos;
        while data.get(pos).is_some_and(|b| !b.is_ascii_whitespace()) {
            pos += 1;
        }
        Some(String::from_utf8_lossy(&data[start..pos]).into_owned())
    };
    if token(data)? != "P6" {
        return None;
    }
    let width: u32 = token(data)?.parse().ok()?;
    let height: u32 = token(data)?.parse().ok()?;
    if token(data)?.parse::<u32>().ok()? != 255 || width == 0 || height == 0 {
        return None;
    }
    // Un único espacio separa la cabecera de los píxeles.
    let start = pos + 1;
    let len = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(3)?;
    let pixels = data.get(start..start.checked_add(len)?)?;
    Some((width, height, pixels))
}

/// Reduce RGB a como mucho `max_w` de ancho (manteniendo el aspecto) y lo devuelve como RGBA.
pub fn to_preview(w: u32, h: u32, rgb: &[u8], max_w: u32) -> Option<(u32, u32, Vec<u8>)> {
    let image = RgbImage::from_raw(w, h, rgb.to_vec())?;
    let image = if w > max_w {
        let nh = ((h as u64 * max_w as u64) / w as u64).max(1) as u32;
        image::imageops::resize(&image, max_w, nh, FilterType::Triangle)
    } else {
        image
    };
    let (w, h) = image.dimensions();
    let mut rgba = Vec::with_capacity(w as usize * h as usize * 4);
    for px in image.as_raw().chunks_exact(3) {
        rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
    }
    Some((w, h, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ppm(w: u32, h: u32, color: [u8; 3]) -> Vec<u8> {
        let mut data = format!("P6\n{w} {h}\n255\n").into_bytes();
        for _ in 0..w * h {
            data.extend_from_slice(&color);
        }
        data
    }

    #[test]
    fn parses_a_p6_ppm_with_and_without_comments() {
        let data = ppm(2, 2, [10, 20, 30]);
        let (w, h, px) = parse_ppm(&data).unwrap();
        assert_eq!((w, h, px.len()), (2, 2, 12));
        assert_eq!(&px[..3], &[10, 20, 30]);

        let mut commented = b"P6\n# hecho por grim\n1 1\n255\n".to_vec();
        commented.extend_from_slice(&[1, 2, 3]);
        assert_eq!(parse_ppm(&commented).unwrap().2, &[1, 2, 3]);
    }

    #[test]
    fn rejects_broken_ppm() {
        assert!(parse_ppm(b"").is_none());
        assert!(parse_ppm(b"P5\n1 1\n255\nx").is_none(), "no es P6");
        assert!(
            parse_ppm(b"P6\n2 2\n255\n\x00\x00").is_none(),
            "faltan píxeles"
        );
        assert!(parse_ppm(b"P6\n0 4\n255\n").is_none(), "ancho cero");
        assert!(
            parse_ppm(b"P6\n1 1\n65535\n\x00\x00\x00\x00\x00\x00").is_none(),
            "16 bits"
        );
        assert!(
            parse_ppm(b"P6\n99999 99999\n255\nxx").is_none(),
            "tamaño absurdo"
        );
    }

    #[test]
    fn downscales_keeping_the_aspect_and_adds_alpha() {
        let (w, h, rgb) = (1920, 1080, ppm(1920, 1080, [200, 40, 40]));
        let (_, _, px) = parse_ppm(&rgb).unwrap();
        let (tw, th, rgba) = to_preview(w, h, px, PREVIEW_W).unwrap();
        assert_eq!((tw, th), (384, 216));
        assert_eq!(rgba.len(), (tw * th * 4) as usize);
        assert_eq!(&rgba[..4], &[200, 40, 40, 255]);
        // Una imagen ya pequeña no se agranda.
        let small = ppm(100, 50, [1, 2, 3]);
        let (sw, sh, spx) = parse_ppm(&small).unwrap();
        assert_eq!(
            to_preview(sw, sh, spx, PREVIEW_W).map(|(a, b, _)| (a, b)),
            Some((100, 50))
        );
    }

    #[test]
    fn stable_ids_come_from_hyprctl_clients() {
        let json = r#"[
            {"address": "0xaa", "stableId": "1f", "mapped": true},
            {"address": "0xbb", "stableId": "20", "mapped": false},
            {"address": "0xcc", "mapped": true},
            {"address": "", "stableId": "21"}
        ]"#;
        let ids = parse_stable_ids(json);
        assert_eq!(ids.len(), 1);
        assert_eq!(ids["0xaa"], "1f");
        assert!(parse_stable_ids("no es json").is_empty());
    }

    #[test]
    fn identifiers_can_never_look_like_a_grim_option() {
        assert!(valid_identifier("1f"));
        assert!(valid_identifier("A0b9"));
        for bad in ["", "-o", "--help", "a b", "x;y", "../x", &"a".repeat(65)] {
            assert!(!valid_identifier(bad), "{bad}");
        }
    }

    /// Necesita `grim` y una sesión Hyprland: `cargo test -- --ignored captures_a_live_window`.
    #[test]
    #[ignore = "requiere grim y una sesión de Hyprland"]
    fn captures_a_live_window() {
        let ids = read_stable_ids();
        let address = ids.keys().next().expect("hay al menos una ventana").clone();
        let mut previews = Previews::default();
        previews.request(&address, Duration::ZERO);
        let started = Instant::now();
        let mut got = Vec::new();
        while got.is_empty() && started.elapsed() < Duration::from_secs(6) {
            thread::sleep(Duration::from_millis(50));
            got = previews.drain();
        }
        let preview = got.first().expect("llegó la miniatura");
        assert_eq!(preview.address, address);
        assert!(preview.width > 0 && preview.width <= PREVIEW_W);
        assert_eq!(
            preview.rgba.len(),
            (preview.width * preview.height * 4) as usize
        );
        assert!(previews.revision() >= 1);
        assert!(
            previews.pending.lock().unwrap().is_empty(),
            "ya no está pendiente"
        );
        println!(
            "miniatura {}x{} en {} ms",
            preview.width,
            preview.height,
            started.elapsed().as_millis()
        );
    }

    #[test]
    fn request_is_deduplicated_and_idle_without_a_thread() {
        let mut previews = Previews::default();
        previews.unavailable.store(true, Ordering::Release);
        previews.request("0xaa", Duration::from_secs(1));
        assert!(previews.tx.is_none(), "apagado: no crea el hilo");
        assert!(previews.drain().is_empty());
        assert_eq!(previews.revision(), 0);
    }
}
