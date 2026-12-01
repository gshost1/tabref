use std::path::PathBuf;

use clap::Subcommand;

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Navigate the current tab and print a snapshot of the loaded page
    Open {
        url: String,
        /// Start Chrome with a throwaway profile when no browser is reachable
        #[arg(long)]
        launch: bool,
        /// With --launch: show the browser window instead of running headless
        #[arg(long)]
        headed: bool,
        /// With --launch: keep the browser's profile (logins, cookies) in DIR across runs
        #[arg(long, value_name = "DIR", requires = "launch")]
        profile: Option<PathBuf>,
        /// Open the address in a new tab, which becomes the current tab
        #[arg(long)]
        new_tab: bool,
        /// Save this browser's downloads in DIR from now on
        #[arg(long, value_name = "DIR", conflicts_with = "no_download_dir")]
        download_dir: Option<PathBuf>,
        /// Forget the folder --download-dir chose
        #[arg(long)]
        no_download_dir: bool,
        /// Cancel a download past this many megabytes (default 500)
        #[arg(long, value_name = "MB")]
        download_max_mb: Option<u64>,
    },
    /// Print the page view: text in reading order, controls with refs
    #[command(hide = true)]
    Snap {
        /// Print navigation, header and footer whole, with a larger budget
        #[arg(short = 'a', long)]
        all: bool,
        /// Print only the part of the page inside this ref
        #[arg(long, value_name = "REF")]
        root: Option<String>,
        /// Rows of long tables and lists to print: 21-40, 21- or 5 (data rows by position; tables label them #N)
        #[arg(long, value_name = "FROM-TO")]
        rows: Option<String>,
        /// Print every line whole: no paragraph, code, dialog or option cuts
        #[arg(long)]
        full: bool,
        /// Start at this line of the view (the cut markers name it)
        #[arg(long, value_name = "LINE", default_value_t = 1)]
        from: usize,
        /// Stop after this line of the view: --from 1 --to 40 prints lines 1-40
        #[arg(long, value_name = "LINE")]
        to: Option<usize>,
    },
    /// Click an element
    #[command(hide = true)]
    Click {
        #[arg(value_name = "TARGET")]
        target: String,
    },
    /// Click an element twice at one point, firing its double-click
    #[command(hide = true)]
    DoubleClick {
        #[arg(value_name = "TARGET")]
        target: String,
    },
    /// Replace a field's text and read it back
    #[command(hide = true)]
    Fill {
        #[arg(value_name = "TARGET")]
        target: String,
        text: String,
    },
    /// Add text after what a field holds, without clearing it, and read it back
    #[command(hide = true)]
    Type {
        #[arg(value_name = "TARGET")]
        target: String,
        text: String,
    },
    /// Choose an option of a <select> by its label, value or text
    #[command(hide = true)]
    Select {
        #[arg(value_name = "TARGET")]
        target: String,
        option: String,
    },
    /// Tick a checkbox, radio button or switch
    #[command(hide = true)]
    Check {
        #[arg(value_name = "TARGET")]
        target: String,
    },
    /// Clear a checkbox or switch
    #[command(hide = true)]
    Uncheck {
        #[arg(value_name = "TARGET")]
        target: String,
    },
    /// Press a key (Enter, Tab, Escape, ArrowDown, Control+a, ...), in REF when given
    #[command(hide = true)]
    Press {
        key: String,
        #[arg(value_name = "TARGET")]
        target: Option<String>,
    },
    /// Move the keyboard focus to an element
    #[command(hide = true)]
    Focus {
        #[arg(value_name = "TARGET")]
        target: String,
    },
    /// Save a PNG of the visible page, or of one element (TARGET)
    ///
    /// The PNG holds whatever the page shows, logged-in content included, and
    /// lands in this directory (often a repository) unless --out names another.
    #[command(hide = true)]
    Screenshot {
        #[arg(value_name = "TARGET")]
        target: Option<String>,
        /// The .png file to write (default: tabref-screenshot-<id>.png in this directory)
        #[arg(long, value_name = "FILE")]
        out: Option<PathBuf>,
    },
    /// Move the pointer over an element
    #[command(hide = true)]
    Hover {
        #[arg(value_name = "TARGET")]
        target: String,
    },
    /// Scroll the page (down, up, left, right) or bring REF into view
    #[command(hide = true)]
    Scroll {
        /// down, up, left, right, or a ref to scroll into view
        #[arg(default_value = "down", value_name = "DIRECTION|REF")]
        direction: String,
        /// Scroll the container that holds this ref instead of the page
        #[arg(value_name = "TARGET")]
        target: Option<String>,
        /// Distance in CSS pixels (default: most of a screen)
        #[arg(long)]
        px: Option<u32>,
        /// Scroll repeatedly until this text is on the page
        #[arg(long, value_name = "TEXT", num_args = 1.., conflicts_with = "to_end")]
        until: Option<Vec<String>>,
        /// Scroll repeatedly until the page stops growing at its end
        #[arg(long)]
        to_end: bool,
    },
    /// Set the files of an <input type=file>
    #[command(hide = true)]
    Upload {
        /// Ref, visible name, or css=SELECTOR for one file input in the main document
        #[arg(value_name = "TARGET")]
        target: String,
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
    /// Search the whole page, text included, for TEXT
    #[command(hide = true)]
    Find {
        /// The text; several words are searched as one text
        #[arg(required = true, num_args = 1..)]
        text: Vec<String>,
        /// Only nodes of this role
        #[arg(long)]
        role: Option<String>,
    },
    /// Print the main content as text, a section, or one element
    #[command(hide = true)]
    Read {
        #[arg(value_name = "TARGET")]
        target: Option<String>,
        /// The main content (the default when no REF is given)
        #[arg(long, conflicts_with_all = ["target", "section"])]
        main: bool,
        /// The section under the heading with this text (exact match first)
        #[arg(long, value_name = "HEADING", conflicts_with = "target")]
        section: Option<String>,
        /// Rows of long tables and lists to print: 21-40, 21- or 5 (data rows by position; tables label them #N)
        #[arg(long, value_name = "FROM-TO")]
        rows: Option<String>,
        /// Start at this line of the text (the cut markers name it)
        #[arg(long, value_name = "LINE", default_value_t = 1)]
        from: usize,
        /// Stop after this line of the text: --from 1 --to 40 prints lines 1-40
        #[arg(long, value_name = "LINE")]
        to: Option<usize>,
    },
    /// Wait until a condition holds (bounded by --timeout)
    #[command(hide = true)]
    Wait {
        /// Until the page shows this text
        #[arg(long)]
        text: Option<String>,
        /// Until the page no longer shows this text
        #[arg(long)]
        gone: Option<String>,
        /// Until the address contains this
        #[arg(long)]
        url: Option<String>,
        /// Until the network has been quiet for 500 ms
        #[arg(long)]
        idle: bool,
        /// Until a download finishes; prints its path, name, address, size and time
        #[arg(long)]
        download: bool,
        /// Until this element (a ref or a name) reaches --state
        #[arg(long = "ref", value_name = "TARGET", requires = "state")]
        target: Option<String>,
        /// The state --ref waits for: enabled, visible, hidden, gone or value=X
        #[arg(long, value_name = "STATE", requires = "target")]
        state: Option<String>,
    },
    /// Run one action or a batch of steps
    Do {
        /// The steps; read from stdin when left out or `-`
        steps: Option<String>,
        /// Time limit of each step, in milliseconds
        #[arg(long, default_value_t = 10_000, value_name = "MS")]
        step_timeout: u64,
    },
    /// Evaluate a JavaScript expression in the page and print its value
    ///
    /// To load more of a page, use `tabref scroll` (many in one `tabref do`):
    /// it waits for what each scroll loads, where a script that scrolls and
    /// sleeps can only guess.
    Js { expression: String },
    /// List, switch, or close tabs, or quit the browser
    Tabs,
    /// Switch to a tab by index or id
    #[command(hide = true)]
    Tab { tab: String },
    /// Close a tab (the current one by default), or quit the browser 'open --launch' started
    #[command(hide = true)]
    Close {
        #[arg(conflicts_with = "browser")]
        tab: Option<String>,
        /// Quit the browser 'open --launch' started (never one tabref did not launch)
        #[arg(long)]
        browser: bool,
        /// Also list the tabs left (titles and URLs); without it only their count is printed
        #[arg(long, conflicts_with = "browser")]
        list: bool,
    },
    /// Opt in to driving your own, logged-in Chrome, or stop (--off)
    #[command(hide = true)]
    Connect {
        /// Attach to your own running browser, found through its remote-debugging file
        #[arg(long, conflicts_with = "off")]
        user_chrome: bool,
        /// With --user-chrome: the browser's user-data directory, when several run
        #[arg(long, value_name = "DIR", requires = "user_chrome")]
        user_data_dir: Option<PathBuf>,
        /// Stop using your browser; later commands go back to tabref's own
        #[arg(long)]
        off: bool,
    },
    /// Print the agent guide (`more` adds the rare commands)
    #[command(hide = true)]
    Skill {
        #[arg(value_parser = ["more"])]
        topic: Option<String>,
    },
    /// Start, inspect or stop the background daemon that keeps the browser connection
    #[command(hide = true)]
    Daemon {
        #[arg(value_parser = ["start", "status", "stop"])]
        action: String,
    },
}

impl Command {
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::Open { .. } => "open",
            Self::Snap { .. } => "snap",
            Self::Click { .. } => "click",
            Self::DoubleClick { .. } => "double-click",
            Self::Fill { .. } => "fill",
            Self::Type { .. } => "type",
            Self::Select { .. } => "select",
            Self::Check { .. } => "check",
            Self::Uncheck { .. } => "uncheck",
            Self::Press { .. } => "press",
            Self::Focus { .. } => "focus",
            Self::Screenshot { .. } => "screenshot",
            Self::Hover { .. } => "hover",
            Self::Scroll { .. } => "scroll",
            Self::Upload { .. } => "upload",
            Self::Find { .. } => "find",
            Self::Read { .. } => "read",
            Self::Wait { .. } => "wait",
            Self::Do { .. } => "do",
            Self::Js { .. } => "js",
            Self::Tabs => "tabs",
            Self::Tab { .. } => "tab",
            Self::Close { .. } => "close",
            Self::Connect { .. } => "connect",
            Self::Skill { .. } => "skill",
            Self::Daemon { .. } => "daemon",
        }
    }
}
