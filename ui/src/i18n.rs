//! The window's texts in Portuguese, English and Spanish. One `Texts` struct, so a language that
//! lacks a text does not compile. Texts with a value use "{}", filled by `fill`.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Pt,
    En,
    Es,
}

impl Lang {
    pub const ALL: [Lang; 3] = [Lang::Pt, Lang::En, Lang::Es];

    pub fn code(self) -> &'static str {
        match self {
            Lang::Pt => "pt",
            Lang::En => "en",
            Lang::Es => "es",
        }
    }

    pub fn from_code(code: &str) -> Option<Lang> {
        Lang::ALL.into_iter().find(|l| l.code() == code)
    }

    /// The language of a locale as the system gives it: "pt_BR.UTF-8", "es-AR", "pt".
    pub fn from_locale(locale: &str) -> Option<Lang> {
        let code = locale
            .split(['_', '-', '.', '@'])
            .next()?
            .to_ascii_lowercase();
        Lang::from_code(&code)
    }

    /// The language the user chose (SAVED), else the system's, else English.
    pub fn pick(saved: Option<&str>, locale: &str) -> Lang {
        saved
            .and_then(Lang::from_code)
            .or_else(|| Lang::from_locale(locale))
            .unwrap_or(Lang::En)
    }

    pub fn texts(self) -> &'static Texts {
        match self {
            Lang::Pt => &PT,
            Lang::En => &EN,
            Lang::Es => &ES,
        }
    }
}

/// "{}" in TEMPLATE replaced by VALUE.
pub fn fill(template: &str, value: impl std::fmt::Display) -> String {
    template.replacen("{}", &value.to_string(), 1)
}

pub struct Texts {
    /// The language's own name, as the language menu shows it.
    pub name: &'static str,
    pub language: &'static str,
    pub choose_lang: &'static str,
    pub choose_text: &'static str,
    pub ok: &'static str,
    pub save: &'static str,
    pub filter: &'static str,
    pub new: &'static str,
    pub attach: &'static str,
    pub rename: &'static str,
    pub detach: &'static str,
    pub kill: &'static str,
    pub name_field: &'static str,
    pub folder: &'static str,
    pub browse: &'static str,
    pub folder_up: &'static str,
    pub folder_home: &'static str,
    pub use_folder: &'static str,
    pub no_folders: &'static str,
    pub cancel: &'static str,
    pub create: &'static str,
    pub in_use: &'static str,
    pub free: &'static str,
    pub none: &'static str,
    pub no_match: &'static str,
    pub new_title: &'static str,
    pub new_text: &'static str,
    pub rename_title: &'static str,
    pub rename_text: &'static str,
    pub kill_title: &'static str,
    pub kill_text: &'static str,
    pub kill_ok: &'static str,
    pub home_warn: &'static str,
    pub no_tm: &'static str,
    pub hint: &'static str,
    pub never_saved: &'static str,
    pub saved: &'static str,
    pub just_now: &'static str,
    pub minutes_ago: &'static str,
    pub hours_ago: &'static str,
    pub days_ago: &'static str,
    pub sessions_one: &'static str,
    pub sessions_many: &'static str,
    pub windows_one: &'static str,
    pub windows_many: &'static str,
    pub in_use_n: &'static str,
    /// "1 needs attention" / "2 need attention".
    pub need_attention_one: &'static str,
    pub need_attention_many: &'static str,
    /// The badge on a session that waits: why.
    pub why_asking: &'static str,
    pub why_bell: &'static str,
    pub why_done: &'static str,
    pub why_quiet: &'static str,
    pub free_one: &'static str,
    pub free_many: &'static str,
    pub active: &'static str,
    pub search: &'static str,
    pub matches_one: &'static str,
    pub matches_many: &'static str,
    pub no_matches: &'static str,
    /// The icon that folds and unfolds the session list (its name for screen readers and its tooltip).
    pub list: &'static str,
    /// The terminal's name for screen readers.
    pub terminal: &'static str,
    // The menu bar.
    pub menu_file: &'static str,
    pub menu_edit: &'static str,
    pub menu_session: &'static str,
    pub menu_view: &'static str,
    pub menu_help: &'static str,
    pub m_new: &'static str,
    pub m_notifications: &'static str,
    pub m_save: &'static str,
    pub quit: &'static str,
    pub loose: &'static str,
    pub m_loose: &'static str,
    pub loose_info: &'static str,
    pub loose_close: &'static str,
    pub loose_title: &'static str,
    pub loose_text: &'static str,
    pub loose_ok: &'static str,
    pub quit_title: &'static str,
    pub quit_text: &'static str,
    pub quit_ok: &'static str,
    pub loose_failed: &'static str,
    pub copy: &'static str,
    pub paste: &'static str,
    pub find_screen: &'static str,
    pub m_open: &'static str,
    pub m_rename: &'static str,
    pub m_detach: &'static str,
    pub m_kill: &'static str,
    pub m_list: &'static str,
    pub m_font: &'static str,
    pub font_default: &'static str,
    pub about: &'static str,
    pub about_text: &'static str,
    /// The logo's name for screen readers.
    pub logo: &'static str,
    // The setup assistant.
    pub wiz_welcome: &'static str,
    pub wiz_welcome_text: &'static str,
    pub next: &'static str,
    pub back: &'static str,
    pub not_now: &'static str,
    pub wiz_choose: &'static str,
    pub wiz_settings: &'static str,
    pub wiz_settings_text: &'static str,
    pub wiz_command: &'static str,
    pub wiz_command_text: &'static str,
    pub wiz_boot: &'static str,
    pub wiz_boot_text: &'static str,
    pub apply: &'static str,
    pub wiz_running: &'static str,
    pub step_conf: &'static str,
    pub step_plugins: &'static str,
    pub step_link: &'static str,
    pub step_boot: &'static str,
    pub retry: &'static str,
    pub wiz_done: &'static str,
    pub wiz_done_text: &'static str,
    pub open_brasa: &'static str,
}

impl Texts {
    /// "1 session" / "2 sessions" from the ONE and MANY templates.
    pub fn count(&self, n: usize, one: &str, many: &str) -> String {
        fill(if n == 1 { one } else { many }, n)
    }
}

const EN: Texts = Texts {
    name: "English",
    language: "Language",
    choose_lang: "Choose the language",
    choose_text: "You can change it later at the top of the window.",
    ok: "OK",
    save: "Save now",
    filter: "Filter sessions",
    new: "+ New",
    attach: "Open in terminal",
    rename: "Rename",
    detach: "Detach",
    kill: "Kill",
    name_field: "Name",
    folder: "Folder",
    browse: "Browse…",
    folder_up: "Up",
    folder_home: "Home",
    use_folder: "Use this folder",
    no_folders: "No folders here",
    cancel: "Cancel",
    create: "Create",
    in_use: "in use",
    free: "free",
    none: "No sessions yet. Create one with New (n).",
    no_match: "No session matches the filter.",
    new_title: "New session",
    new_text: "It starts in this folder and keeps running in the background.",
    rename_title: "Rename \"{}\"",
    rename_text: "Only the name changes; what runs in it keeps running.",
    kill_title: "Kill \"{}\"?",
    kill_text: "Everything running in it stops. This cannot be undone.",
    kill_ok: "Kill it",
    home_warn: "\"{}\" runs in ~ (no folder of its own).",
    no_tm: "tm was not found. Install Brasa with: make setup (in the repository folder).",
    hint: "Enter opens · n new · r rename · d detach · Delete kills · s saves · / filters · f searches the screen · click the screen to type in it",
    never_saved: "no save yet",
    saved: "last save {}",
    just_now: "just now",
    minutes_ago: "{} min ago",
    hours_ago: "{} h ago",
    days_ago: "{} days ago",
    sessions_one: "{} session",
    sessions_many: "{} sessions",
    windows_one: "{} window",
    windows_many: "{} windows",
    in_use_n: "{} in use",
    need_attention_one: "{} needs attention",
    need_attention_many: "{} need attention",
    why_asking: "asking",
    why_bell: "bell",
    why_done: "finished",
    why_quiet: "quiet",
    free_one: "{} free",
    free_many: "{} free",
    active: "active: {}",
    search: "Search the screen",
    matches_one: "{} match",
    matches_many: "{} matches",
    no_matches: "No match",
    list: "Sessions",
    terminal: "Terminal",
    menu_file: "File",
    menu_edit: "Edit",
    menu_session: "Session",
    menu_view: "View",
    menu_help: "Help",
    m_new: "New session…",
    m_notifications: "Notifications",
    m_save: "Save all sessions",
    quit: "Quit",
    loose: "Loose terminal",
    m_loose: "New loose terminal",
    loose_info: "loose terminal: it ends with the window",
    loose_close: "Close",
    loose_title: "Close \"{}\"?",
    loose_text: "A program is still running in it. Closing stops it.",
    loose_ok: "Close it",
    quit_title: "Close Brasa?",
    quit_text: "A loose terminal is still running a program. Closing the window stops it.",
    quit_ok: "Close the window",
    loose_failed: "Could not open a terminal",
    copy: "Copy",
    paste: "Paste",
    find_screen: "Find on screen",
    m_open: "Open in a terminal window",
    m_rename: "Rename session…",
    m_detach: "Detach clients",
    m_kill: "Kill session…",
    m_list: "Session list",
    m_font: "Terminal font",
    font_default: "Default",
    about: "About Brasa",
    about_text: "Manage your tmux sessions: see them, open them, save them and bring them back after a restart.",
    logo: "Brasa logo",
    wiz_welcome: "Welcome to Brasa",
    wiz_welcome_text: "Brasa keeps your terminal sessions running in the background and brings them back after a restart. A few choices and it is ready.",
    next: "Next",
    back: "Back",
    not_now: "Not now",
    wiz_choose: "What to set up",
    wiz_settings: "tmux settings from Brasa",
    wiz_settings_text: "Mouse, colors and your sessions saved every 15 minutes. An existing ~/.tmux.conf is kept as a backup.",
    wiz_command: "The tm command in the terminal",
    wiz_command_text: "The same actions as this window from any terminal: tm ls, tm attach NAME...",
    wiz_boot: "Bring the sessions back after a restart",
    wiz_boot_text: "tmux starts when you log in and restores the last save. Needs the tmux settings.",
    apply: "Set up",
    wiz_running: "Setting up...",
    step_conf: "tmux settings",
    step_plugins: "Saving and restoring (plugins)",
    step_link: "The tm command",
    step_boot: "Start at login",
    retry: "Try again",
    wiz_done: "All set",
    wiz_done_text: "Your sessions now keep running in the background. Create the first one with New.",
    open_brasa: "Open Brasa",
};

const PT: Texts = Texts {
    name: "Português",
    language: "Idioma",
    choose_lang: "Escolha o idioma",
    choose_text: "Dá para trocar depois, no topo da janela.",
    ok: "OK",
    save: "Salvar agora",
    filter: "Filtrar sessões",
    new: "+ Nova",
    attach: "Abrir no terminal",
    rename: "Renomear",
    detach: "Desconectar",
    kill: "Encerrar",
    name_field: "Nome",
    folder: "Pasta",
    browse: "Procurar…",
    folder_up: "Subir",
    folder_home: "Início",
    use_folder: "Usar esta pasta",
    no_folders: "Nenhuma pasta aqui",
    cancel: "Cancelar",
    create: "Criar",
    in_use: "em uso",
    free: "livre",
    none: "Nenhuma sessão ainda. Crie uma em Nova (n).",
    no_match: "Nenhuma sessão bate com o filtro.",
    new_title: "Nova sessão",
    new_text: "Ela começa nesta pasta e continua rodando em segundo plano.",
    rename_title: "Renomear \"{}\"",
    rename_text: "Só o nome muda; o que roda nela continua rodando.",
    kill_title: "Encerrar \"{}\"?",
    kill_text: "Tudo que roda nela para. Não dá para desfazer.",
    kill_ok: "Encerrar sessão",
    home_warn: "\"{}\" roda em ~ (sem pasta própria).",
    no_tm: "O tm não foi encontrado. Instale o Brasa com: make setup (na pasta do repositório).",
    hint: "Enter abre · n nova · r renomeia · d desconecta · Delete encerra · s salva · / filtra · f busca na tela · clique na tela para digitar nela",
    never_saved: "nenhum save ainda",
    saved: "último save {}",
    just_now: "agora há pouco",
    minutes_ago: "há {} min",
    hours_ago: "há {} h",
    days_ago: "há {} dias",
    sessions_one: "{} sessão",
    sessions_many: "{} sessões",
    windows_one: "{} janela",
    windows_many: "{} janelas",
    in_use_n: "{} em uso",
    need_attention_one: "{} precisa de atenção",
    need_attention_many: "{} precisam de atenção",
    why_asking: "perguntando",
    why_bell: "chamou",
    why_done: "terminou",
    why_quiet: "quieta",
    free_one: "{} livre",
    free_many: "{} livres",
    active: "ativa: {}",
    search: "Buscar na tela",
    matches_one: "{} ocorrência",
    matches_many: "{} ocorrências",
    no_matches: "Nada encontrado",
    list: "Sessões",
    terminal: "Terminal",
    menu_file: "Arquivo",
    menu_edit: "Editar",
    menu_session: "Sessão",
    menu_view: "Exibir",
    menu_help: "Ajuda",
    m_new: "Nova sessão…",
    m_notifications: "Notificações",
    m_save: "Salvar todas as sessões",
    quit: "Sair",
    loose: "Terminal avulso",
    m_loose: "Novo terminal avulso",
    loose_info: "terminal avulso: termina junto com a janela",
    loose_close: "Fechar",
    loose_title: "Fechar \"{}\"?",
    loose_text: "Ainda há um programa rodando nele. Fechar o encerra.",
    loose_ok: "Fechar terminal",
    quit_title: "Fechar a Brasa?",
    quit_text: "Um terminal avulso ainda tem um programa rodando. Fechar a janela o encerra.",
    quit_ok: "Fechar a janela",
    loose_failed: "Não foi possível abrir um terminal",
    copy: "Copiar",
    paste: "Colar",
    find_screen: "Buscar na tela",
    m_open: "Abrir em uma janela de terminal",
    m_rename: "Renomear sessão…",
    m_detach: "Desconectar clientes",
    m_kill: "Encerrar sessão…",
    m_list: "Lista de sessões",
    m_font: "Fonte do terminal",
    font_default: "Padrão",
    about: "Sobre o Brasa",
    about_text: "Gerencie suas sessões do tmux: veja, abra, salve e traga de volta depois de reiniciar.",
    logo: "logo do Brasa",
    wiz_welcome: "Boas-vindas ao Brasa",
    wiz_welcome_text: "O Brasa mantém suas sessões de terminal rodando em segundo plano e as traz de volta depois de reiniciar. Algumas escolhas e está pronto.",
    next: "Próximo",
    back: "Voltar",
    not_now: "Agora não",
    wiz_choose: "O que configurar",
    wiz_settings: "Configurações do tmux do Brasa",
    wiz_settings_text: "Mouse, cores e suas sessões salvas a cada 15 minutos. Um ~/.tmux.conf que já exista fica guardado como backup.",
    wiz_command: "O comando tm no terminal",
    wiz_command_text: "As mesmas ações desta janela em qualquer terminal: tm ls, tm attach NOME...",
    wiz_boot: "Trazer as sessões de volta depois de reiniciar",
    wiz_boot_text: "O tmux inicia quando você entra no sistema e restaura o último save. Precisa das configurações do tmux.",
    apply: "Configurar",
    wiz_running: "Configurando...",
    step_conf: "Configurações do tmux",
    step_plugins: "Salvar e restaurar (plugins)",
    step_link: "O comando tm",
    step_boot: "Iniciar ao entrar no sistema",
    retry: "Tentar de novo",
    wiz_done: "Tudo pronto",
    wiz_done_text: "Suas sessões agora continuam rodando em segundo plano. Crie a primeira em Nova.",
    open_brasa: "Abrir o Brasa",
};

const ES: Texts = Texts {
    name: "Español",
    language: "Idioma",
    choose_lang: "Elige el idioma",
    choose_text: "Puedes cambiarlo después, arriba en la ventana.",
    ok: "OK",
    save: "Guardar ahora",
    filter: "Filtrar sesiones",
    new: "+ Nueva",
    attach: "Abrir en terminal",
    rename: "Renombrar",
    detach: "Desconectar",
    kill: "Cerrar",
    name_field: "Nombre",
    folder: "Carpeta",
    browse: "Examinar…",
    folder_up: "Subir",
    folder_home: "Inicio",
    use_folder: "Usar esta carpeta",
    no_folders: "No hay carpetas aquí",
    cancel: "Cancelar",
    create: "Crear",
    in_use: "en uso",
    free: "libre",
    none: "Aún no hay sesiones. Crea una en Nueva (n).",
    no_match: "Ninguna sesión coincide con el filtro.",
    new_title: "Nueva sesión",
    new_text: "Empieza en esta carpeta y sigue ejecutándose en segundo plano.",
    rename_title: "Renombrar \"{}\"",
    rename_text: "Solo cambia el nombre; lo que corre en ella sigue corriendo.",
    kill_title: "¿Cerrar \"{}\"?",
    kill_text: "Todo lo que corre en ella se detiene. No se puede deshacer.",
    kill_ok: "Cerrar sesión",
    home_warn: "\"{}\" corre en ~ (sin carpeta propia).",
    no_tm: "No se encontró tm. Instala Brasa con: make setup (en la carpeta del repositorio).",
    hint: "Enter abre · n nueva · r renombra · d desconecta · Supr cierra · s guarda · / filtra · f busca en la pantalla · haz clic en la pantalla para escribir",
    never_saved: "sin guardados aún",
    saved: "último guardado {}",
    just_now: "hace un momento",
    minutes_ago: "hace {} min",
    hours_ago: "hace {} h",
    days_ago: "hace {} días",
    sessions_one: "{} sesión",
    sessions_many: "{} sesiones",
    windows_one: "{} ventana",
    windows_many: "{} ventanas",
    in_use_n: "{} en uso",
    need_attention_one: "{} necesita atención",
    need_attention_many: "{} necesitan atención",
    why_asking: "preguntando",
    why_bell: "llamó",
    why_done: "terminó",
    why_quiet: "quieta",
    free_one: "{} libre",
    free_many: "{} libres",
    active: "activa: {}",
    search: "Buscar en la pantalla",
    matches_one: "{} coincidencia",
    matches_many: "{} coincidencias",
    no_matches: "Sin coincidencias",
    list: "Sesiones",
    terminal: "Terminal",
    menu_file: "Archivo",
    menu_edit: "Editar",
    menu_session: "Sesión",
    menu_view: "Ver",
    menu_help: "Ayuda",
    m_new: "Nueva sesión…",
    m_notifications: "Notificaciones",
    m_save: "Guardar todas las sesiones",
    quit: "Salir",
    loose: "Terminal suelto",
    m_loose: "Nuevo terminal suelto",
    loose_info: "terminal suelto: termina con la ventana",
    loose_close: "Cerrar",
    loose_title: "¿Cerrar \"{}\"?",
    loose_text: "Todavía hay un programa en ejecución. Al cerrar, se detiene.",
    loose_ok: "Cerrar terminal",
    quit_title: "¿Cerrar Brasa?",
    quit_text: "Un terminal suelto aún ejecuta un programa. Al cerrar la ventana, se detiene.",
    quit_ok: "Cerrar la ventana",
    loose_failed: "No se pudo abrir un terminal",
    copy: "Copiar",
    paste: "Pegar",
    find_screen: "Buscar en la pantalla",
    m_open: "Abrir en una ventana de terminal",
    m_rename: "Renombrar sesión…",
    m_detach: "Desconectar clientes",
    m_kill: "Terminar sesión…",
    m_list: "Lista de sesiones",
    m_font: "Fuente de la terminal",
    font_default: "Predeterminada",
    about: "Acerca de Brasa",
    about_text: "Gestiona tus sesiones de tmux: míralas, ábrelas, guárdalas y recupéralas después de reiniciar.",
    logo: "logo de Brasa",
    wiz_welcome: "Te damos la bienvenida a Brasa",
    wiz_welcome_text: "Brasa mantiene tus sesiones de terminal en segundo plano y las recupera después de reiniciar. Unas pocas opciones y está listo.",
    next: "Siguiente",
    back: "Atrás",
    not_now: "Ahora no",
    wiz_choose: "Qué configurar",
    wiz_settings: "Configuración de tmux de Brasa",
    wiz_settings_text: "Ratón, colores y tus sesiones guardadas cada 15 minutos. Un ~/.tmux.conf existente se guarda como copia.",
    wiz_command: "El comando tm en la terminal",
    wiz_command_text: "Las mismas acciones de esta ventana desde cualquier terminal: tm ls, tm attach NOMBRE...",
    wiz_boot: "Recuperar las sesiones después de reiniciar",
    wiz_boot_text: "tmux se inicia al entrar en el sistema y restaura el último guardado. Necesita la configuración de tmux.",
    apply: "Configurar",
    wiz_running: "Configurando...",
    step_conf: "Configuración de tmux",
    step_plugins: "Guardar y restaurar (plugins)",
    step_link: "El comando tm",
    step_boot: "Iniciar al entrar en el sistema",
    retry: "Reintentar",
    wiz_done: "Todo listo",
    wiz_done_text: "Tus sesiones ahora siguen en segundo plano. Crea la primera con Nueva.",
    open_brasa: "Abrir Brasa",
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_go_both_ways() {
        for l in Lang::ALL {
            assert_eq!(Lang::from_code(l.code()), Some(l));
        }
        assert_eq!(Lang::Pt.code(), "pt");
        assert_eq!(Lang::from_code("de"), None);
        assert_eq!(Lang::from_code(""), None);
    }

    #[test]
    fn locales_as_systems_write_them() {
        assert_eq!(Lang::from_locale("pt_BR.UTF-8"), Some(Lang::Pt));
        assert_eq!(Lang::from_locale("es-AR"), Some(Lang::Es));
        assert_eq!(Lang::from_locale("en_US"), Some(Lang::En));
        assert_eq!(Lang::from_locale("PT_br"), Some(Lang::Pt));
        assert_eq!(Lang::from_locale("de_DE.UTF-8"), None);
        assert_eq!(Lang::from_locale("C"), None);
        assert_eq!(Lang::from_locale(""), None);
    }

    #[test]
    fn the_saved_choice_wins_then_the_system_then_english() {
        assert_eq!(Lang::pick(Some("es"), "pt_BR.UTF-8"), Lang::Es);
        assert_eq!(Lang::pick(None, "pt_BR.UTF-8"), Lang::Pt);
        assert_eq!(Lang::pick(Some("xx"), "pt_BR.UTF-8"), Lang::Pt);
        assert_eq!(Lang::pick(None, "C"), Lang::En);
    }

    #[test]
    fn each_language_names_itself() {
        let names: Vec<_> = Lang::ALL.iter().map(|l| l.texts().name).collect();
        assert_eq!(names, ["Português", "English", "Español"]);
    }

    #[test]
    fn templates_keep_their_placeholder_in_every_language() {
        for l in Lang::ALL {
            let t = l.texts();
            for (field, s) in [
                ("rename_title", t.rename_title),
                ("kill_title", t.kill_title),
                ("loose_title", t.loose_title),
                ("home_warn", t.home_warn),
                ("saved", t.saved),
                ("minutes_ago", t.minutes_ago),
                ("hours_ago", t.hours_ago),
                ("days_ago", t.days_ago),
                ("sessions_one", t.sessions_one),
                ("sessions_many", t.sessions_many),
                ("windows_one", t.windows_one),
                ("windows_many", t.windows_many),
                ("in_use_n", t.in_use_n),
                ("need_attention_one", t.need_attention_one),
                ("need_attention_many", t.need_attention_many),
                ("free_one", t.free_one),
                ("free_many", t.free_many),
                ("active", t.active),
                ("matches_one", t.matches_one),
                ("matches_many", t.matches_many),
            ] {
                assert_eq!(s.matches("{}").count(), 1, "{:?}.{field}: {s:?}", l);
            }
        }
    }

    #[test]
    fn fill_and_plurals() {
        assert_eq!(fill("ativa: {}", "vim"), "ativa: vim");
        let t = Lang::Pt.texts();
        assert_eq!(t.count(1, t.sessions_one, t.sessions_many), "1 sessão");
        assert_eq!(t.count(2, t.sessions_one, t.sessions_many), "2 sessões");
        assert_eq!(t.count(0, t.sessions_one, t.sessions_many), "0 sessões");
        let e = Lang::En.texts();
        assert_eq!(e.count(1, e.windows_one, e.windows_many), "1 window");
    }
}
