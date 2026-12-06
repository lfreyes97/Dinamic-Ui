//! Control remoto del shell: un socket Unix + un modo CLI (`dinamic-ui --toggle`).
//! Así se puede manejar la UI con keybinds de Hyprland sin depender de que
//! el surface layer tenga el foco del teclado.

use std::{
    env, fs,
    io::{Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
};

/// Claves aceptadas por `--tune=<clave>=<valor>`.
pub const TUNE_KEYS: &str = "taskbar.side=top|right|bottom|left · taskbar.size=<px> · \
    taskbar.autohide=on|off · topbar.height=<px> · topbar.enabled=on|off · \
    taskbar.enabled=on|off · taskbar.tools=on|off · taskbar.align=center|start|end · \
    bar.max_state=notch|compact|bar|panel · \
    sizes.bar_h|panel_h|island_w|bar_w=<px> · notifications.ttl_secs=<1-60> · \
    overview.previews=on|off · overview.strip_h_side=top|bottom · overview.strip_v_side=left|right · overview.strip_h_height|strip_v_width=<px|0.2> · workspaces.count=<4-20> · config.save=1 · workspaces.layout=dwindle|master|scrolling · theme.scheme=<nombre> · theme.contrast_correction=on|off · theme.accent=default|base08..base0F · dock.activate=<px> · dock.hold=<px> · \
    needs.hold=<segundos> · \
    switcher.style=cards|filmstrip|grid|list|stack|windows|cascade";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Toggle,
    Expand,
    Collapse,
    Panel,
    Quit,
    Reload,
    Compact,
    Notch,
    Overview,
    Activities,
    Dashboard,
    ConfigPanel,
    OverviewStripH,
    OverviewStripV,
    WindowSwitcher,
    WindowSwitcherPrev,
    WorkspaceSwitcher,
    WorkspaceSwitcherPrev,
    SwitcherConfirm,
    SwitcherStyleNext,
    Taskbar,
    Topbar,
    Menu,
    OsdVolume,
    OsdBrightness,
    Screenshots,
    /// Ajuste interno en caliente: `tune:<clave>=<valor>`.
    Tune(String),
}

impl Command {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Toggle => "toggle",
            Self::Expand => "expand",
            Self::Collapse => "collapse",
            Self::Panel => "panel",
            Self::Quit => "quit",
            Self::Reload => "reload",
            Self::Compact => "compact",
            Self::Notch => "notch",
            Self::Overview => "overview",
            Self::Activities => "activities",
            Self::Dashboard => "dashboard",
            Self::ConfigPanel => "config-panel",
            Self::OverviewStripH => "overview-strip-h",
            Self::OverviewStripV => "overview-strip-v",
            Self::WindowSwitcher => "window-switcher",
            Self::WindowSwitcherPrev => "window-switcher-prev",
            Self::WorkspaceSwitcher => "workspace-switcher",
            Self::WorkspaceSwitcherPrev => "workspace-switcher-prev",
            Self::SwitcherConfirm => "switcher-confirm",
            Self::SwitcherStyleNext => "switcher-style-next",
            Self::Taskbar => "taskbar",
            Self::Topbar => "topbar",
            Self::Menu => "menu",
            Self::OsdVolume => "osd-volume",
            Self::OsdBrightness => "osd-brightness",
            Self::Screenshots => "screenshots",
            Self::Tune(_) => "tune",
        }
    }

    /// Representación en el socket: los comandos con payload añaden `:` + valor.
    pub fn wire(&self) -> String {
        match self {
            Self::Tune(payload) => format!("tune:{payload}"),
            other => other.name().to_string(),
        }
    }

    /// Feature de Cargo que implementa el comando y si este binario la incluye.
    /// `None`: lo atiende el núcleo (siempre disponible).
    pub(crate) fn feature(&self) -> Option<(&'static str, bool)> {
        match self {
            Self::Toggle
            | Self::Expand
            | Self::Collapse
            | Self::Panel
            | Self::Compact
            | Self::Notch => Some(("bar", cfg!(feature = "bar"))),
            Self::Overview | Self::OverviewStripH | Self::OverviewStripV => {
                Some(("overview", cfg!(feature = "overview")))
            }
            Self::WindowSwitcher
            | Self::WindowSwitcherPrev
            | Self::WorkspaceSwitcher
            | Self::WorkspaceSwitcherPrev
            | Self::SwitcherConfirm
            | Self::SwitcherStyleNext => Some(("switcher", cfg!(feature = "switcher"))),
            Self::Activities => Some(("activities", cfg!(feature = "activities"))),
            Self::Dashboard => Some(("dashboard", cfg!(feature = "dashboard"))),
            Self::ConfigPanel => Some(("config-panel", cfg!(feature = "config-panel"))),
            Self::Taskbar => Some(("taskbar", cfg!(feature = "taskbar"))),
            Self::Topbar => Some(("topbar", cfg!(feature = "topbar"))),
            Self::Menu => Some(("command-menu", cfg!(feature = "command-menu"))),
            Self::OsdVolume | Self::OsdBrightness => Some(("osd", cfg!(feature = "osd"))),
            Self::Screenshots => Some(("screenshots", cfg!(feature = "screenshots"))),
            Self::Quit | Self::Reload | Self::Tune(_) => None,
        }
    }

    pub(crate) fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        if let Some(payload) = s.strip_prefix("tune:").or_else(|| s.strip_prefix("tune=")) {
            return Some(Self::Tune(payload.to_string()));
        }
        match s {
            "toggle" => Some(Self::Toggle),
            "expand" => Some(Self::Expand),
            "collapse" => Some(Self::Collapse),
            "panel" => Some(Self::Panel),
            "quit" => Some(Self::Quit),
            "reload" => Some(Self::Reload),
            "compact" => Some(Self::Compact),
            "notch" => Some(Self::Notch),
            "overview" => Some(Self::Overview),
            // `overview-activities` era el nombre antiguo: se acepta para no romper atajos.
            "activities" | "overview-activities" => Some(Self::Activities),
            "dashboard" => Some(Self::Dashboard),
            // `config` es el nombre corto para el atajo.
            "config-panel" | "config" => Some(Self::ConfigPanel),
            "overview-strip-h" => Some(Self::OverviewStripH),
            "overview-strip-v" => Some(Self::OverviewStripV),
            "window-switcher" => Some(Self::WindowSwitcher),
            "window-switcher-prev" => Some(Self::WindowSwitcherPrev),
            "workspace-switcher" => Some(Self::WorkspaceSwitcher),
            "workspace-switcher-prev" => Some(Self::WorkspaceSwitcherPrev),
            "switcher-confirm" => Some(Self::SwitcherConfirm),
            "switcher-style-next" => Some(Self::SwitcherStyleNext),
            "taskbar" => Some(Self::Taskbar),
            "topbar" => Some(Self::Topbar),
            "menu" => Some(Self::Menu),
            "osd-volume" => Some(Self::OsdVolume),
            "osd-brightness" => Some(Self::OsdBrightness),
            "screenshots" => Some(Self::Screenshots),
            _ => None,
        }
    }
}

pub fn socket_path() -> Option<PathBuf> {
    let runtime = env::var("XDG_RUNTIME_DIR").ok()?;
    Some(PathBuf::from(runtime).join("dinamic-ui.sock"))
}

/// Si el binario se llamó con un comando, lo envía y devuelve el código de salida.
pub fn handle_cli() -> Option<i32> {
    let arg = env::args().nth(1)?;
    let arg = arg.trim_start_matches('-');
    let command = Command::parse(arg)?;
    if let Command::Tune(payload) = &command {
        if payload == "?" {
            eprintln!("[dinamic-ui] claves --tune: {TUNE_KEYS}");
            return Some(0);
        }
    }
    if let Some((feature, false)) = command.feature() {
        eprintln!(
            "[dinamic-ui] `--{arg}` no disponible: este binario se compiló sin la feature `{feature}`"
        );
        return Some(1);
    }

    let Some(path) = socket_path() else {
        eprintln!("[dinamic-ui] XDG_RUNTIME_DIR no definido");
        return Some(1);
    };
    match UnixStream::connect(&path) {
        Ok(mut stream) => {
            let _ = stream.write_all(command.wire().as_bytes());
            Some(0)
        }
        Err(e) => {
            eprintln!("[dinamic-ui] no se pudo conectar con el shell: {e}");
            Some(1)
        }
    }
}

pub struct ControlServer {
    listener: UnixListener,
    path: PathBuf,
}

impl ControlServer {
    pub fn new() -> std::io::Result<Self> {
        let path = socket_path().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotFound, "XDG_RUNTIME_DIR no definido")
        })?;
        let _ = fs::remove_file(&path);
        let listener = UnixListener::bind(&path)?;
        listener.set_nonblocking(true)?;
        Ok(Self { listener, path })
    }

    /// Clonar el listener para registrarlo como fuente de calloop (level-triggered).
    pub fn try_clone_listener(&self) -> std::io::Result<UnixListener> {
        self.listener.try_clone()
    }

    pub fn poll(&mut self) -> Vec<Command> {
        let mut commands = Vec::new();
        while let Ok((mut stream, _)) = self.listener.accept() {
            let mut buf = [0u8; 128];
            if let Ok(n) = stream.read(&mut buf) {
                let text = String::from_utf8_lossy(&buf[..n]);
                if let Some(command) = Command::parse(&text) {
                    commands.push(command);
                }
            }
        }
        commands
    }
}

impl Drop for ControlServer {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}
