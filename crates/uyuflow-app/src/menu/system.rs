//! The same menus in the menu bar of macOS.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use egui::{Context, Key, KeyboardShortcut};
use muda::accelerator::{Accelerator, Code, Modifiers};
use muda::{CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};

use super::{Item, MENUS};
use crate::command::Command;
use crate::state::State;

enum Entry {
    Plain(MenuItem),
    Switch(CheckMenuItem),
}

/// A command in the menu with the state that was shown last.
struct Shown {
    command: Command,
    entry: Entry,
    text: String,
    enabled: bool,
    on: Option<bool>,
}

pub struct SystemMenu {
    /// Dropping it would empty the menu bar.
    _menu: Menu,
    entries: Vec<Shown>,
    recent: Submenu,
    paths: Vec<PathBuf>,
    chosen: Receiver<String>,
}

pub enum Choice {
    Do(Command),
    Open(PathBuf),
}

const RECENT: &str = "recent-";

impl SystemMenu {
    /// Replaces the menu that the window library installs. Call once the application runs.
    pub fn install(ctx: &Context) -> muda::Result<Self> {
        let mut entries = Vec::new();
        let recent = Submenu::new("Open Recent", false);
        // The system shows the name of the application as title of the first menu.
        let app = Submenu::new("uyuflow", true);
        let line = PredefinedMenuItem::separator;
        add(&app, &mut entries, Command::About)?;
        app.append(&line())?;
        add(&app, &mut entries, Command::Settings)?;
        app.append_items(&[
            &line(),
            &PredefinedMenuItem::services(None),
            &line(),
            &PredefinedMenuItem::hide(None),
            &PredefinedMenuItem::hide_others(None),
            &PredefinedMenuItem::show_all(None),
            &line(),
        ])?;
        add(&app, &mut entries, Command::Quit)?;

        let menu = Menu::new();
        menu.append(&app)?;
        for (title, items) in MENUS {
            let sub = Submenu::new(title, true);
            fill(&sub, items, &mut entries, &recent)?;
            if *title == "Help" {
                let window = Submenu::with_items(
                    "Window",
                    true,
                    &[&PredefinedMenuItem::minimize(None), &PredefinedMenuItem::maximize(Some("Zoom")), &line(), &PredefinedMenuItem::bring_all_to_front(None)],
                )?;
                menu.append_items(&[&window, &sub])?;
                window.set_as_windows_menu_for_nsapp();
                sub.set_as_help_menu_for_nsapp();
            } else {
                menu.append(&sub)?;
            }
        }
        menu.init_for_nsapp();

        let (send, chosen) = channel();
        let ctx = ctx.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
            // The receiver only goes away with the application.
            let _ = send.send(e.id.0);
            ctx.request_repaint();
        })));
        Ok(Self { _menu: menu, entries, recent, paths: Vec::new(), chosen })
    }

    /// What was chosen since the last call.
    pub fn chosen(&self) -> Vec<Choice> {
        let choice = |id: String| match id.strip_prefix(RECENT) {
            Some(n) => self.paths.get(n.parse::<usize>().ok()?).cloned().map(Choice::Open),
            None => self.entries.get(id.parse::<usize>().ok()?).map(|e| Choice::Do(e.command)),
        };
        self.chosen.try_iter().filter_map(choice).collect()
    }

    /// Shows names, marks and availability as they are now. An open dialog blocks the menus.
    pub fn sync(&mut self, s: &State, blocked: bool) {
        for e in &mut self.entries {
            let (text, enabled, on) = (
                e.command.menu_text(s),
                (e.command == Command::Quit || !blocked) && e.command.is_enabled(s),
                e.command.is_on(s),
            );
            if text != e.text {
                match &e.entry {
                    Entry::Plain(i) => i.set_text(&text),
                    Entry::Switch(i) => i.set_text(&text),
                }
                e.text = text;
            }
            if enabled != e.enabled {
                match &e.entry {
                    Entry::Plain(i) => i.set_enabled(enabled),
                    Entry::Switch(i) => i.set_enabled(enabled),
                }
                e.enabled = enabled;
            }
            // The system changes the mark by itself at a click, so it is set each time.
            if let (Entry::Switch(i), Some(on)) = (&e.entry, on)
                && (i.is_checked() != on || e.on != Some(on))
            {
                i.set_checked(on);
                e.on = Some(on);
            }
        }
        if self.paths != s.prefs.recent {
            while self.recent.remove_at(0).is_some() {}
            self.paths.clone_from(&s.prefs.recent);
            for (i, p) in self.paths.iter().enumerate() {
                let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                // The list only lacks an entry when this fails.
                let _ = self.recent.append(&MenuItem::with_id(format!("{RECENT}{i}"), name, true, None));
            }
        }
        let any = !blocked && !self.paths.is_empty();
        if self.recent.is_enabled() != any {
            self.recent.set_enabled(any);
        }
    }
}

fn fill(menu: &Submenu, items: &[Item], entries: &mut Vec<Shown>, recent: &Submenu) -> muda::Result<()> {
    let mut line = false;
    for item in items {
        match item {
            // These have their place in the application menu.
            Item::Do(Command::Settings | Command::Quit | Command::About) => continue,
            Item::Line => {
                line = true;
                continue;
            }
            _ if line => menu.append(&PredefinedMenuItem::separator())?,
            _ => {}
        }
        line = false;
        match item {
            Item::Do(c) => add(menu, entries, *c)?,
            Item::Recent => menu.append(recent)?,
            Item::Sub(title, items) => {
                let sub = Submenu::new(title, true);
                fill(&sub, items, entries, recent)?;
                menu.append(&sub)?;
            }
            Item::Line => {}
        }
    }
    Ok(())
}

fn add(menu: &Submenu, entries: &mut Vec<Shown>, c: Command) -> muda::Result<()> {
    let (id, text, key) = (entries.len().to_string(), c.label(), accelerator(c));
    let entry = if c.is_switch() {
        Entry::Switch(CheckMenuItem::with_id(id, text, true, false, key))
    } else {
        Entry::Plain(MenuItem::with_id(id, text, true, key))
    };
    let item: &dyn IsMenuItem = match &entry {
        Entry::Plain(i) => i,
        Entry::Switch(i) => i,
    };
    menu.append(item)?;
    entries.push(Shown { command: c, entry, text: text.into(), enabled: true, on: None });
    Ok(())
}

/// Key of a menu entry. The menu bar gets keys before the window does. The ones that also edit text are left out,
/// so that they reach the text field; the window handles them.
fn accelerator(c: Command) -> Option<Accelerator> {
    if matches!(c, Command::Undo | Command::Redo | Command::SelectAll | Command::Delete) {
        return None;
    }
    let KeyboardShortcut { modifiers: m, logical_key } = c.shortcut()?;
    let mut mods = Modifiers::empty();
    mods.set(Modifiers::META, m.command);
    mods.set(Modifiers::SHIFT, m.shift);
    mods.set(Modifiers::ALT, m.alt);
    let name = logical_key.name();
    let code: Code = match logical_key {
        Key::Plus => Code::Equal,
        Key::Minus => Code::Minus,
        Key::Comma => Code::Comma,
        _ if name.len() == 1 && name.starts_with(|c: char| c.is_ascii_digit()) => format!("Digit{name}").parse().ok()?,
        _ if name.len() == 1 => format!("Key{name}").parse().ok()?,
        _ => name.parse().ok()?,
    };
    Some(Accelerator::new(mods, code))
}
