# Panel de configuración (system-conf)

Páginas de ajustes con navegación lateral (feature `config-panel`, comando `--config-panel`, alias
`--config`). Código: `src/ui/config_panel.rs`; vistas previas: `src/ui/preview_config.rs`.
Plan: Fase 6.5 de `docs/WIDGETS_PLAN.md`. Guía visual: `docs/config-panel-mockup.html` (líneas de
diseño, no medidas).

**Estado: panel de solo lectura con controles en vivo.** Muestra los valores reales de la
configuración cargada y permite cambiar en vivo: el estilo de `Alt+Tab` (Switcher), `notifications.ttl_secs` (selector −/+,
1 a 60 s), el **layout manager global** de Hyprland (página Workspaces; se aplica con `hyprctl eval` y no se guarda en `hyprland.lua`), la página **Tema y colores** (esquema incluido, corrección de contraste y slot de acento;
la paleta se reconstruye al instante) y **toda la página Barras**, la página **Overviews** (lado y tamaño de las franjas) y `workspaces.count` (con protección: no baja de un workspace en uso) (techo de expansión, tamaños, topbar y taskbar; interruptores,
selectores segmentados y −/+ con los mismos límites que `config.rs`).
Cada cambio se encola como `tune:<clave>=<valor>` en `Shared.pending_tune` y `main.rs` lo aplica
con `apply_tune()`; no se escribe `config.toml`. Para conservarlos hay un botón **Guardar** (ver «Persistencia»).

## Qué hay

- **Ventana** centrada al 80 % de la pantalla, con navegación a la izquierda, cabecera con el
  título y la descripción de la página, cuerpo con scroll y un pie con la nota de solo lectura.
  `Esc` cierra; `↑` y `↓` pasan a la página visible anterior o siguiente. Un clic en la
  navegación cambia de página. Un clic fuera de la ventana cierra el panel.
- **Navegación agrupada** como en el mockup: «Apariencia y vistas» (Tema y colores, Barras,
  Overviews, Dashboard), «Comportamiento» (Workspaces, Notificaciones, Dock, Atajos) y «Sistema»
  (config.toml). Un grupo sin páginas visibles no aparece.
- **Solo lo compilado.** Cada página declara de qué features depende (basta una). Si ninguna está
  compilada, la página no aparece en la navegación (`Page::features`, `visible_pages`):

  | Página | Features |
  |---|---|
  | Tema y colores, Atajos, config.toml | siempre |
  | Barras | `bar`, `topbar`, `taskbar` |
  | Overviews | `overview` |
  | Dashboard | `dashboard` |
  | Workspaces | `bar`, `overview` (lo usan la barra y los overviews) |
  | Notificaciones | `notifications` |
  | Dock | `dock` |
  | Switcher | `switcher` |

  Dentro de «Barras», cada tarjeta (isla y barra, topbar, taskbar) solo aparece si su feature
  está compilada. Atajos lista solo los comandos cuya feature está compilada.
- **Escala local**: `scale(alto) = (alto / 720).clamp(1.0, 1.6)` para márgenes, filas, iconos y
  textos. Probado a 1366×768 y 1920×1080 (`target/ui-preview/config*.png`).
- **Colores solo de tokens**: `palette.*`, `Palette::scrim`, `sheen` y `with_alpha`.

### Páginas y datos reales

Todos los valores vienen de `state.shared.config` (tipo `Config`), salvo lo indicado.

| Página | Muestra | Clave |
|---|---|---|
| Tema y colores | esquema configurado (o «black-metal (por defecto)»), contraste WCAG, acento, overrides de token | `theme.scheme` / `theme.name`, `theme.contrast_correction`, `theme.accent`, `theme.surface`, `border`, `badge`, `text`, `muted` |
| Tema y colores | cuadrícula con los 22 tokens de `Palette` en uso (nombre, `#RRGGBB`, opacidad si es translúcido) | `theme::current()` |
| Barras · isla y barra | techo de expansión (Notch / Compacto / Barra / Panel) y tamaños | `bar.max_state`, `sizes.bar_h`, `panel_h`, `island_w`, `bar_w` |
| Barras · topbar | activa y altura | `topbar.enabled`, `topbar.height` |
| Barras · taskbar | activa, lado, grosor y autohide | `taskbar.enabled`, `side`, `size`, `autohide` |
| Overviews | lado y tamaño de las dos franjas; el tamaño muestra el porcentaje y los píxeles reales en esta pantalla | `overview.strip_h_side`, `strip_h_height`, `strip_v_side`, `strip_v_width` |
| Workspaces | número y nombre de cada workspace (o «sin nombre») | `workspaces.count`, `workspaces.names` |
| Workspaces · layout | layout manager global (chips Dwindle/Master/Scrolling, **en vivo**) y el `tiledLayout` real de cada workspace (solo lectura) | `general:layout` y `hyprctl -j workspaces` vía `SystemInfo` |
| Notificaciones | tiempo en la isla | `notifications.ttl_secs` |
| Dock | activado y apps fijadas | `dock.enabled`, `dock.pinned` |
| Switcher | estilo activo y siete chips cliqueables | `switcher.style` |
| config.toml | ruta (con `~`) y el texto del archivo, en monoespaciado y con scroll; comentarios, secciones y líneas en tonos distintos | archivo de `config::path()` |

Los interruptores y selectores son **de solo lectura**, salvo los chips de **Switcher**: al hacer
clic se aplica el estilo en memoria con `--tune` (sin escribir el archivo). La fila «Estilo activo»
se actualiza en el siguiente frame: `View.cfg` apunta a `shared.config`, que `apply_tune` refresca.

### config.toml

Se lee **una vez al abrir** el panel (`on_command`), no en cada frame. Si no existe, la página
dice «No hay config.toml: se usan los valores por defecto». Si no se puede leer, muestra el
error. Si el archivo cambia mientras el panel está abierto, no se ve hasta volver a abrirlo.

### Atajos

Lista de `dinamic-ui --<comando>` con su descripción. **Espejo a mano** de `Command` en
`src/control.rs` (`COMMANDS` en `config_panel.rs`, con su feature). Habría que derivarla de allí
(hoy no hay una lista de comandos exportada). Un test comprueba que los nombres son únicos, pero
no que coincidan con `control.rs`. No se inventan atajos de teclado: los keybinds de Hyprland no
están en este repositorio.

## Persistencia

El pie del panel tiene el botón **Guardar (N)**: escribe en `config.toml` los cambios que hiciste
desde el panel (`N` = cambios pendientes; solo cuentan las claves guardables). También se puede
pedir con `--tune=config.save=1`. El previewer nunca escribe el archivo.

- **Qué se guarda** (`persist::KEYS`): `taskbar.*`, `topbar.*`, `bar.max_state`, `sizes.*`, `overview.strip_*`, `workspaces.count`,
  `notifications.ttl_secs`, `theme.scheme|contrast_correction|accent` y `switcher.style`. No se
  guarda `workspaces.layout` (es una acción de Hyprland, no configuración).
- **Comentarios y orden**: se editan con `toml_edit`; el valor cambia en su sitio y conserva el
  comentario de su línea. Un archivo con `[tabla]` en línea no se reescribe (se avisa).
- **Seguridad**: el resultado se valida con el mismo `Config` que lee el shell; la versión anterior
  queda en `config.toml.bak` (solo la última); la escritura es atómica (temporal + `rename`). Un
  archivo que no es TOML válido nunca se pisa.
- **Archivo inexistente**: se crea **mínimo** (encabezado + solo lo guardado), no desde
  `config.example.toml`, porque la plantilla trae valores activos (dock, tema…) que cambiarían la
  sesión sin avisar.
- **Variables `DINAMIC_UI_*`** (`BAR_H`, `PANEL_H`, `THEME`, `SWITCHER_STYLE`, `SWITCHER_ANIMATION`)
  siguen mandando sobre el archivo al cargar; el pie lo avisa si alguna está definida.
- **Límite conocido**: en un archivo sin ninguna tabla (solo comentarios), las tablas nuevas se
  escriben **encima** de esos comentarios, no debajo.

## Qué no es real (y por qué)

El mockup tiene controles que la configuración actual no tiene. No se muestran como si
funcionaran, y tampoco se inventa su valor:

- **Dashboard**: `config.toml` no tiene sección de dashboard. La página dice que su diseño y sus
  widgets se decidirán con `layout.toml` (Fase 6.3).
- **Overviews**: «estilo por defecto» y «animación de entrada» no existen en `OverviewConfig`.
- **Tema**: los esquemas incluidos se eligen con chips (`theme::builtin_names()`). Un esquema desde
  archivo y los overrides de token (`surface`, `border`, `badge`, `text`, `muted`) o un acento en hex
  se muestran pero solo se editan en `config.toml`: no hay selector de color.
- **Workspaces**: el interruptor «Nombres» del mockup no existe; los nombres se listan.
- **Notificaciones**: «No molestar», «Posición» y el estado del servidor freedesktop no están en
  la configuración.
- **Dock**: la zona de detección del autohide no está en la configuración.
- **Atajos de Hyprland** (`hyprland/dinamic-ui.conf`): no se leen.
- **Topbar**: los elementos visibles (`topbar.elements`) no existen en la configuración.

## Pendiente

- [x] ~~Editar y guardar `config.toml` conservando comentarios~~ (botón Guardar; ver «Persistencia»).
      Falta: recargar la vista de `config.toml` tras guardar y guardar los ajustes que hoy no
      tienen clave en `--tune` (dock, overview, workspaces).
- [ ] **Validar el archivo** antes de mostrarlo como «válido»: hoy se muestra el texto tal cual,
      sin comprobar que el TOML parsea (el shell conserva la configuración anterior si falla).
- [ ] **Derivar `COMMANDS` de `src/control.rs`** en lugar de copiarla.
- [ ] **Añadir a la configuración** lo que el mockup prevé y hoy no existe (sección de dashboard,
      estilo por defecto de overview, elementos de la topbar, «No molestar» y posición de
      notificaciones), cada cosa con su consumidor. Sin consumidor, no entra en la página.
- [ ] **Persistir los cambios en vivo** (empezando por `switcher.style`) en `config.toml` con
      `toml_edit`, conservando comentarios. Hoy el chip cambia la sesión, no el archivo.
- [ ] **Hacer interactivas las demás páginas** con las claves ya existentes de `--tune`
      (`taskbar.side`, `taskbar.size`, `taskbar.autohide`, `topbar.height`, `dock.activate`, `dock.hold`).
- [ ] **Recarga en vivo** al cambiar el archivo mientras el panel está abierto.
- [ ] **Acciones del sistema** (wifi, volumen, brillo): fuera del panel de ajustes.
- [ ] **Verificación en el R7** de lo que la vista previa no cubre: clics, el cierre al pulsar
      fuera y el desplazamiento de las páginas con la rueda.

## Verificación

- `cargo test config_panel`: 19 tests de la lógica pura (visibilidad por features, páginas,
  comandos, rects a 1366×768 y 1920×1080, navegación, formato de valores, lectura del archivo).
- `just preview`: `target/ui-preview/config.png` (1366×768), `config-1080p.png`, `config-paleta.png`
  (una pantalla más alta, para ver la paleta completa) y una imagen por página
  (`config-bars`, `config-overviews`, `config-dashboard`, `config-workspaces`,
  `config-notifications`, `config-dock`, `config-keys`, `config-toml`). Los datos son los de
  `config.example.toml` parseado con `Config`.
- `just lint-matrix` y `just lint-colors`: ver el informe de la sesión.
