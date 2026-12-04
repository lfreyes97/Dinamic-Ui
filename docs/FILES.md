# Visor de directorios (`files`)

Maqueta de aplicación de escritorio construida sobre este repo. Sirve para
probar hasta dónde llega el reutilizable del shell, **no es un gestor de
archivos**: solo enumera, ordena, filtra y navega por directorios. No abre,
copia ni mueve nada; la vista previa de archivos está explícitamente marcada
como no implementada.

## Arrancar

```sh
just files          # cargo run --bin files --features previewer
```

Requiere la feature `previewer` porque comparte `eframe` con el previewer.
`just ci-fast` y `just ci` ejecutan sus tests y clippy con esa feature; la
matriz `just check-matrix` / `just lint-matrix` cubre la variante completa.
No necesita Hyprland: es una ventana normal (winit + wgpu vía eframe).

## Qué se reutiliza del shell

- `gfx::install_fonts`: Inter configurable + Phosphor, igual que el previewer.
- `theme::Palette::load()` y `theme.rs`: esquema base16 de la config; el binario
  traduce los tokens a `egui::Visuals` en `apply_theme`. No hay colores fijos
  (`just lint-colors` lo verifica).
- `egui_phosphor::regular`: iconos de carpeta, enlace y tipo de archivo.
- `config::init()` / `config::get()`: tema y fuentes del usuario, sin escribir
  `config.toml`.

## Qué NO se reutiliza (a propósito)

- El layer surface a pantalla completa, `input_region`, reservas y z-order de
  `src/main.rs`: son infraestructura de shell, no de aplicación.
- Hyprland IPC, el hilo `sysinfo`, el modelo `Shared`/`Needs` y la cola de
  acciones: una app no los necesita.
- `appicons`: resuelve clases de ventanas `.desktop`, no tipos MIME; aquí no
  aporta nada y además exigiría la feature `icons`.

## Comportamiento actual

- Doble clic en una carpeta entra; `Subir` y `Inicio` navegan; la barra de
  ruta acepta absolutas, `~` y relativas al directorio actual (Enter).
- Orden por nombre (sin distinción de mayúsculas), tamaño o fecha;
  directorios siempre primero.
- Filtro por substring; `Esc` lo limpia.
- La barra inferior muestra el estado y la selección actual.
- Los symlinks se identifican como tales y no se siguen: doble clic sobre
  uno avisa de que la vista previa no está implementada, aunque apunte a
  una carpeta.

## Siguiente paso natural

Extraer `theme` + `apply_theme` + los helpers de iconos a un crate `kit`
compartido, y crear un segundo binario de editor de texto (`ropey` para el
buffer, resaltado opcional). La lógica de dominio —lectura de archivos, undo,
persistencia— es nueva: este repo solo aporta la base visual y de render.
