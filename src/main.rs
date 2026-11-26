// Vault: личные данные и напоминания. Окно в тёмном стиле, как в примере Helper.
// Запуск: cargo run --release

#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

use chrono::{DateTime, Duration as ChronoDuration, Local, NaiveDateTime, TimeZone};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Margin, RichText, ScrollArea,
    Sense, Stroke, Vec2,
};
use notify_rust::Notification;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

// ───────────────────────── Цвета ─────────────────────────

const BG: Color32 = Color32::from_rgb(31, 31, 31);
const SIDE_BG: Color32 = Color32::from_rgb(24, 24, 24);
const FIELD_BG: Color32 = Color32::from_rgb(48, 49, 52);
const CARD_BG: Color32 = Color32::from_rgb(41, 42, 45);
const TEXT: Color32 = Color32::from_rgb(232, 234, 237);
const MUTED: Color32 = Color32::from_rgb(154, 160, 166);
const LINK: Color32 = Color32::from_rgb(138, 180, 248);
const RED: Color32 = Color32::from_rgb(242, 139, 130);
const YELLOW: Color32 = Color32::from_rgb(253, 214, 99);
const GREEN: Color32 = Color32::from_rgb(129, 201, 149);

const APP_NAME: &str = "Vault";

// ───────────────────────── Список функций ─────────────────────────
// Чтобы добавить новую функцию: 1) новый пункт в enum Tool,
// 2) запись в TOOLS, 3) метод *_ui в impl App, 4) строка в match в update().

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Home,
    Data,
    Reminders,
    Settings,
}

struct ToolInfo {
    tool: Tool,
    name: &'static str,
    desc: &'static str,
    category: &'static str,
    color: Color32,
}

const CATS: [&str; 4] = ["Все", "Данные", "Уведомления", "Система"];

const TOOLS: &[ToolInfo] = &[
    ToolInfo {
        tool: Tool::Data,
        name: "Мои данные",
        desc: "Личные записи: название и значение. Можно скрывать пароли и номера, копировать в один клик.",
        category: "Данные",
        color: LINK,
    },
    ToolInfo {
        tool: Tool::Reminders,
        name: "Напоминания",
        desc: "Задайте дату и время, и в нужный момент на компьютер придёт уведомление.",
        category: "Уведомления",
        color: YELLOW,
    },
    ToolInfo {
        tool: Tool::Settings,
        name: "Настройки",
        desc: "Автозапуск вместе с Windows, проверка уведомлений, расположение файла данных.",
        category: "Система",
        color: GREEN,
    },
];

// ───────────────────────── Данные и хранение ─────────────────────────

#[derive(Serialize, Deserialize, Clone)]
struct Entry {
    id: u32,
    title: String,
    value: String,
    #[serde(default)]
    secret: bool,
}

#[derive(Serialize, Deserialize, Clone)]
struct Reminder {
    id: u32,
    title: String,
    #[serde(default)]
    note: String,
    when: DateTime<Local>,
    fired: bool,
}

#[derive(Serialize, Deserialize, Default)]
struct Store {
    #[serde(default)]
    entries: Vec<Entry>,
    #[serde(default)]
    reminders: Vec<Reminder>,
    #[serde(default)]
    next_id: u32,
}

/// Общее состояние: его читает окно и фоновый поток напоминаний.
struct Shared {
    store: Store,
    /// Сработавшие напоминания, которые показываются в окне, пока их не закроют.
    alerts: Vec<String>,
    /// Последняя ошибка работы с файлом.
    error: Option<String>,
}

type SharedRef = Arc<Mutex<Shared>>;

fn lock(shared: &SharedRef) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

fn data_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join(APP_NAME).join("vault.json")
}

impl Shared {
    fn load() -> Self {
        let path = data_path();
        let mut error = None;
        let store = match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<Store>(&text) {
                Ok(s) => s,
                Err(e) => {
                    // Не перезаписываем повреждённый файл: сохраняем его копию.
                    let bad = path.with_extension("bad.json");
                    let _ = std::fs::rename(&path, &bad);
                    error = Some(format!(
                        "Файл данных повреждён ({e}). Копия сохранена: {}",
                        bad.display()
                    ));
                    Store::default()
                }
            },
            Err(_) => Store::default(),
        };
        Shared { store, alerts: Vec::new(), error }
    }
}

fn save(shared: &mut Shared) {
    let path = data_path();
    let result = (|| -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = serde_json::to_string_pretty(&shared.store).map_err(std::io::Error::other)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &path)
    })();
    if let Err(e) = result {
        shared.error = Some(format!("Не удалось сохранить данные: {e}"));
    }
}

// ───────────────────────── Время ─────────────────────────

const DATE_FMT: &str = "%Y-%m-%d %H:%M";

/// Форматы: "2026-12-31 18:30", "+30m", "+2h", "+3d".
fn parse_when(s: &str) -> Result<DateTime<Local>, String> {
    let s = s.trim();
    if let Some(rest) = s.strip_prefix('+') {
        if rest.len() < 2 {
            return Err("Неверный формат. Примеры: +30m, +2h, +3d".into());
        }
        let (num, unit) = rest.split_at(rest.len() - 1);
        let n: i64 = num.parse().map_err(|_| "Неверное число в таймере".to_string())?;
        let delta = match unit {
            "m" => ChronoDuration::try_minutes(n),
            "h" => ChronoDuration::try_hours(n),
            "d" => ChronoDuration::try_days(n),
            _ => return Err("Единицы: m (минуты), h (часы), d (дни)".into()),
        }
        .ok_or_else(|| "Слишком большое значение таймера".to_string())?;
        return Local::now()
            .checked_add_signed(delta)
            .ok_or_else(|| "Слишком большое значение таймера".to_string());
    }
    let naive = NaiveDateTime::parse_from_str(s, DATE_FMT)
        .map_err(|_| "Формат даты: ГГГГ-ММ-ДД ЧЧ:ММ, например 2026-12-31 18:30".to_string())?;
    Local
        .from_local_datetime(&naive)
        .earliest()
        .ok_or_else(|| "Такого локального времени не существует".to_string())
}

fn fmt_when(d: &DateTime<Local>) -> String {
    d.format(DATE_FMT).to_string()
}

fn fmt_remaining(d: ChronoDuration) -> String {
    let secs = d.num_seconds();
    if secs <= 0 {
        return "сейчас".to_string();
    }
    let days = secs / 86_400;
    let hours = (secs % 86_400) / 3_600;
    let mins = (secs % 3_600) / 60;
    if days > 0 {
        format!("{days} д {hours} ч")
    } else if hours > 0 {
        format!("{hours} ч {mins} мин")
    } else if mins > 0 {
        format!("{mins} мин")
    } else {
        format!("{secs} с")
    }
}

// ───────────────────────── Уведомления ─────────────────────────

fn send_notification(title: &str, body: &str) {
    let _ = Notification::new().summary(title).body(body).show();
}

/// Фоновый поток: раз в 5 секунд ищет наступившие напоминания и шлёт уведомления.
/// Работает независимо от окна, поэтому уведомления приходят и при свёрнутом окне.
/// Напоминания, время которых прошло, пока программа была закрыта, сработают при запуске.
fn spawn_watcher(shared: SharedRef, ctx: egui::Context) {
    std::thread::spawn(move || loop {
        let due: Vec<(String, String)> = {
            let mut g = lock(&shared);
            let now = Local::now();
            let mut due = Vec::new();
            for r in g.store.reminders.iter_mut().filter(|r| !r.fired && r.when <= now) {
                r.fired = true;
                let mut body = if (now - r.when).num_minutes() >= 1 {
                    format!("Запланировано на {} (пропущено, пока программа была закрыта)", fmt_when(&r.when))
                } else {
                    format!("Время: {}", fmt_when(&r.when))
                };
                if !r.note.trim().is_empty() {
                    body = format!("{}\n{}", r.note.trim(), body);
                }
                due.push((r.title.clone(), body));
            }
            if !due.is_empty() {
                for (t, _) in &due {
                    g.alerts.push(t.clone());
                }
                save(&mut g);
            }
            due
        };

        if !due.is_empty() {
            for (title, body) in &due {
                send_notification(title, body);
            }
            ctx.request_repaint();
        }
        std::thread::sleep(Duration::from_secs(5));
    });
}

// ───────────────────────── Автозапуск (Windows) ─────────────────────────

#[cfg(windows)]
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

#[cfg(windows)]
fn reg_run(args: &[&str]) -> bool {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("reg")
        .args(args)
        .creation_flags(0x0800_0000) // без мигающего консольного окна
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[cfg(windows)]
fn autostart_enabled() -> bool {
    reg_run(&["query", RUN_KEY, "/v", APP_NAME])
}

#[cfg(windows)]
fn set_autostart(on: bool) -> bool {
    if on {
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        let cmd = format!("\"{}\" --minimized", exe.display());
        reg_run(&["add", RUN_KEY, "/v", APP_NAME, "/t", "REG_SZ", "/d", cmd.as_str(), "/f"])
    } else {
        reg_run(&["delete", RUN_KEY, "/v", APP_NAME, "/f"])
    }
}

#[cfg(not(windows))]
fn autostart_enabled() -> bool {
    false
}

#[cfg(not(windows))]
fn set_autostart(_on: bool) -> bool {
    false
}

// ───────────────────────── Мелкие помощники интерфейса ─────────────────────────

fn setup_style(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = BG;
    v.extreme_bg_color = FIELD_BG;
    v.selection.bg_fill = Color32::from_rgb(48, 80, 140);
    v.selection.stroke = Stroke::new(1.0_f32, TEXT);
    let radius = CornerRadius::same(18);
    v.widgets.noninteractive.corner_radius = radius;
    v.widgets.inactive.corner_radius = radius;
    v.widgets.hovered.corner_radius = radius;
    v.widgets.active.corner_radius = radius;
    v.widgets.inactive.weak_bg_fill = FIELD_BG;
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(63, 64, 68);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(78, 80, 86);
    v.widgets.inactive.bg_stroke = Stroke::NONE;
    ctx.set_visuals(v);

    ctx.style_mut(|s| {
        s.spacing.item_spacing = Vec2::new(10.0, 10.0);
        s.spacing.button_padding = Vec2::new(14.0, 7.0);
    });
}

fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    Frame::new()
        .fill(CARD_BG)
        .corner_radius(CornerRadius::same(16))
        .inner_margin(Margin::same(18))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
    ui.add_space(8.0);
}

fn header(ui: &mut egui::Ui, title: &str, sub: &str) {
    ui.label(RichText::new(title).size(28.0).color(TEXT));
    ui.label(RichText::new(sub).size(14.0).color(MUTED));
    ui.add_space(12.0);
}

fn pill_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(text).color(TEXT)).min_size(Vec2::new(0.0, 34.0)))
        .on_hover_cursor(CursorIcon::PointingHand)
}

fn accent_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(text).color(Color32::from_rgb(32, 33, 36)))
            .fill(LINK)
            .min_size(Vec2::new(0.0, 34.0)),
    )
    .on_hover_cursor(CursorIcon::PointingHand)
}

fn copy_button(ui: &mut egui::Ui, text: &str) {
    if pill_button(ui, "Копировать").clicked() {
        ui.ctx().copy_text(text.to_string());
    }
}

fn side_button(ui: &mut egui::Ui, label: &str, dot: Color32, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::click());
    let bg = if selected {
        Color32::from_rgb(48, 56, 78)
    } else if resp.hovered() {
        Color32::from_rgb(40, 41, 44)
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(20), bg);
    ui.painter().circle_filled(rect.left_center() + Vec2::new(22.0, 0.0), 6.0, dot);
    ui.painter().text(
        rect.left_center() + Vec2::new(40.0, 0.0),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(15.0),
        if selected { LINK } else { TEXT },
    );
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

// ───────────────────────── Приложение ─────────────────────────

struct App {
    shared: SharedRef,
    /// Запуск с ключом --minimized (автозапуск): свернуть окно при первом кадре.
    start_minimized: bool,
    tool: Tool,
    search: String,
    tab: usize,

    // «Мои данные»
    d_search: String,
    d_title: String,
    d_value: String,
    d_secret: bool,
    d_edit: Option<u32>,
    revealed: HashSet<u32>,

    // «Напоминания»
    r_title: String,
    r_note: String,
    r_when: String,
    r_error: String,

    // «Настройки»
    autostart: bool,
    settings_msg: String,
}

fn default_when() -> String {
    (Local::now() + ChronoDuration::hours(1)).format(DATE_FMT).to_string()
}

impl App {
    fn new(shared: SharedRef, start_minimized: bool) -> Self {
        App {
            shared,
            start_minimized,
            tool: Tool::Home,
            search: String::new(),
            tab: 0,

            d_search: String::new(),
            d_title: String::new(),
            d_value: String::new(),
            d_secret: false,
            d_edit: None,
            revealed: HashSet::new(),

            r_title: String::new(),
            r_note: String::new(),
            r_when: default_when(),
            r_error: String::new(),

            autostart: autostart_enabled(),
            settings_msg: String::new(),
        }
    }

    // ── каркас окна ──

    fn sidebar(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("sidebar")
            .exact_width(240.0)
            .resizable(false)
            .frame(Frame::new().fill(SIDE_BG).inner_margin(Margin::same(12)))
            .show(ctx, |ui| {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let letters = [("V", LINK), ("a", RED), ("u", YELLOW), ("l", LINK), ("t", GREEN)];
                    for (l, c) in letters {
                        ui.label(RichText::new(l).size(30.0).strong().color(c));
                    }
                });
                ui.add_space(14.0);

                if side_button(ui, "Главная", MUTED, self.tool == Tool::Home).clicked() {
                    self.tool = Tool::Home;
                    self.search.clear();
                    self.tab = 0;
                }
                ui.add_space(4.0);
                ui.separator();
                ui.add_space(4.0);

                for t in TOOLS {
                    if side_button(ui, t.name, t.color, self.tool == t.tool).clicked() {
                        self.tool = t.tool;
                    }
                }
            });
    }

    fn top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("top")
            .frame(Frame::new().fill(BG).inner_margin(Margin::symmetric(32, 12)))
            .show(ctx, |ui| {
                Frame::new()
                    .fill(FIELD_BG)
                    .corner_radius(CornerRadius::same(26))
                    .inner_margin(Margin::symmetric(20, 10))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut self.search)
                                    .hint_text("Поиск функции")
                                    .frame(false)
                                    .desired_width(560.0)
                                    .font(FontId::proportional(16.0)),
                            );
                            if resp.changed() && !self.search.is_empty() {
                                self.tool = Tool::Home;
                            }
                            if !self.search.is_empty()
                                && ui
                                    .add(egui::Button::new(RichText::new("×").size(20.0).color(MUTED)).frame(false))
                                    .clicked()
                            {
                                self.search.clear();
                            }
                        });
                    });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 22.0;
                    for (i, name) in CATS.iter().enumerate() {
                        let active = self.tab == i && self.tool == Tool::Home;
                        let color = if active { LINK } else { MUTED };
                        let resp = ui
                            .add(egui::Label::new(RichText::new(*name).size(14.0).color(color)).sense(Sense::click()))
                            .on_hover_cursor(CursorIcon::PointingHand);
                        if active {
                            let r = resp.rect;
                            ui.painter().line_segment(
                                [r.left_bottom() + Vec2::new(0.0, 7.0), r.right_bottom() + Vec2::new(0.0, 7.0)],
                                Stroke::new(3.0_f32, LINK),
                            );
                        }
                        if resp.clicked() {
                            self.tab = i;
                            self.tool = Tool::Home;
                        }
                    }
                });
                ui.add_space(8.0);
            });
    }

    /// Ошибки и сработавшие напоминания: показываются поверх любой страницы.
    fn banners_ui(&mut self, ui: &mut egui::Ui) {
        let shared = self.shared.clone();
        let mut g = lock(&shared);

        if let Some(err) = g.error.clone() {
            card(ui, |ui| {
                ui.label(RichText::new("Ошибка").size(13.0).color(RED));
                ui.label(RichText::new(err).color(TEXT));
                if pill_button(ui, "Закрыть").clicked() {
                    g.error = None;
                }
            });
        }

        if !g.alerts.is_empty() {
            let list = g.alerts.clone();
            card(ui, |ui| {
                ui.label(RichText::new("Сработали напоминания").size(13.0).color(YELLOW));
                for a in &list {
                    ui.label(RichText::new(a.as_str()).size(18.0).color(TEXT));
                }
                if pill_button(ui, "Понятно").clicked() {
                    g.alerts.clear();
                }
            });
        }
    }

    // ── главная ──

    fn home_ui(&mut self, ui: &mut egui::Ui) {
        if self.search.trim().is_empty() && self.tab == 0 {
            let (entries, pending, next) = {
                let g = lock(&self.shared);
                let next = g
                    .store
                    .reminders
                    .iter()
                    .filter(|r| !r.fired)
                    .min_by_key(|r| r.when)
                    .map(|r| (r.title.clone(), r.when));
                (
                    g.store.entries.len(),
                    g.store.reminders.iter().filter(|r| !r.fired).count(),
                    next,
                )
            };
            card(ui, |ui| {
                ui.label(RichText::new("Обзор").size(13.0).color(LINK));
                ui.label(
                    RichText::new(format!("Записей: {entries}. Напоминаний ожидает: {pending}."))
                        .size(16.0)
                        .color(TEXT),
                );
                if let Some((title, when)) = next {
                    ui.label(
                        RichText::new(format!(
                            "Ближайшее: {title}, {} (через {})",
                            fmt_when(&when),
                            fmt_remaining(when - Local::now())
                        ))
                        .size(14.0)
                        .color(MUTED),
                    );
                }
            });
        }
        ui.add_space(6.0);

        let q = self.search.trim().to_lowercase();
        let mut open: Option<Tool> = None;
        let mut shown = 0;

        for t in TOOLS {
            if self.tab != 0 && t.category != CATS[self.tab] {
                continue;
            }
            if !q.is_empty()
                && !(t.name.to_lowercase().contains(&q)
                    || t.desc.to_lowercase().contains(&q)
                    || t.category.to_lowercase().contains(&q))
            {
                continue;
            }
            shown += 1;
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 7.0, t.color);
                ui.label(RichText::new(format!("{APP_NAME} › {}", t.category)).size(12.0).color(MUTED));
            });
            let title = ui
                .add(egui::Label::new(RichText::new(t.name).size(20.0).color(LINK)).sense(Sense::click()))
                .on_hover_cursor(CursorIcon::PointingHand);
            if title.clicked() {
                open = Some(t.tool);
            }
            ui.label(RichText::new(t.desc).size(14.0).color(MUTED));
            ui.add_space(14.0);
        }

        if shown == 0 {
            ui.label(RichText::new("Ничего не найдено. Попробуйте другое слово.").color(MUTED));
        }
        if let Some(t) = open {
            self.tool = t;
        }
    }

    // ── мои данные ──

    fn data_ui(&mut self, ui: &mut egui::Ui) {
        header(ui, "Мои данные", "Записи хранятся в файле на этом компьютере (путь указан в настройках).");
        let shared = self.shared.clone();
        let mut g = lock(&shared);
        let mut changed = false;

        card(ui, |ui| {
            let caption = if self.d_edit.is_some() { "Редактирование записи" } else { "Новая запись" };
            ui.label(RichText::new(caption).size(13.0).color(LINK));
            ui.add(
                egui::TextEdit::singleline(&mut self.d_title)
                    .desired_width(f32::INFINITY)
                    .hint_text("Название, например: Паспорт"),
            );
            ui.add(
                egui::TextEdit::multiline(&mut self.d_value)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY)
                    .hint_text("Значение"),
            );
            ui.checkbox(&mut self.d_secret, "Скрывать значение (для паролей и номеров)");
            ui.horizontal(|ui| {
                let can = !self.d_title.trim().is_empty();
                let label = if self.d_edit.is_some() { "Сохранить изменения" } else { "Добавить" };
                if ui.add_enabled_ui(can, |ui| accent_button(ui, label)).inner.clicked() {
                    let title = self.d_title.trim().to_string();
                    let value = self.d_value.clone();
                    match self.d_edit {
                        Some(id) => {
                            if let Some(e) = g.store.entries.iter_mut().find(|e| e.id == id) {
                                e.title = title;
                                e.value = value;
                                e.secret = self.d_secret;
                            }
                        }
                        None => {
                            g.store.next_id += 1;
                            let id = g.store.next_id;
                            g.store.entries.push(Entry { id, title, value, secret: self.d_secret });
                        }
                    }
                    self.d_title.clear();
                    self.d_value.clear();
                    self.d_secret = false;
                    self.d_edit = None;
                    changed = true;
                }
                if self.d_edit.is_some() && pill_button(ui, "Отмена").clicked() {
                    self.d_title.clear();
                    self.d_value.clear();
                    self.d_secret = false;
                    self.d_edit = None;
                }
            });
        });

        ui.add(
            egui::TextEdit::singleline(&mut self.d_search)
                .desired_width(f32::INFINITY)
                .hint_text("Поиск по названию"),
        );
        ui.add_space(4.0);

        let q = self.d_search.trim().to_lowercase();
        let mut delete: Option<u32> = None;
        let mut edit: Option<u32> = None;
        let mut shown = 0;

        for e in g.store.entries.iter() {
            if !q.is_empty() && !(e.title.to_lowercase().contains(&q) || (!e.secret && e.value.to_lowercase().contains(&q))) {
                continue;
            }
            shown += 1;
            card(ui, |ui| {
                ui.label(RichText::new(e.title.as_str()).size(20.0).color(LINK));
                let hidden = e.secret && !self.revealed.contains(&e.id);
                let text = if hidden { "••••••••".to_string() } else { e.value.clone() };
                ui.label(RichText::new(text).size(15.0).color(TEXT));
                ui.horizontal(|ui| {
                    if e.secret {
                        let label = if hidden { "Показать" } else { "Скрыть" };
                        if pill_button(ui, label).clicked() {
                            if hidden {
                                self.revealed.insert(e.id);
                            } else {
                                self.revealed.remove(&e.id);
                            }
                        }
                    }
                    copy_button(ui, &e.value);
                    if pill_button(ui, "Изменить").clicked() {
                        edit = Some(e.id);
                    }
                    if pill_button(ui, "Удалить").clicked() {
                        delete = Some(e.id);
                    }
                });
            });
        }
        if shown == 0 {
            ui.label(RichText::new("Записей нет.").color(MUTED));
        }

        if let Some(id) = edit {
            if let Some(e) = g.store.entries.iter().find(|e| e.id == id) {
                self.d_title = e.title.clone();
                self.d_value = e.value.clone();
                self.d_secret = e.secret;
                self.d_edit = Some(id);
            }
        }
        if let Some(id) = delete {
            g.store.entries.retain(|e| e.id != id);
            self.revealed.remove(&id);
            if self.d_edit == Some(id) {
                self.d_edit = None;
                self.d_title.clear();
                self.d_value.clear();
                self.d_secret = false;
            }
            changed = true;
        }
        if changed {
            save(&mut g);
        }
    }

    // ── напоминания ──

    fn reminders_ui(&mut self, ui: &mut egui::Ui) {
        header(
            ui,
            "Напоминания",
            "Уведомление придёт на компьютер, пока программа запущена (можно свернуть окно).",
        );
        let shared = self.shared.clone();
        let mut g = lock(&shared);
        let mut changed = false;

        card(ui, |ui| {
            ui.label(RichText::new("Новое напоминание").size(13.0).color(LINK));
            ui.add(
                egui::TextEdit::singleline(&mut self.r_title)
                    .desired_width(f32::INFINITY)
                    .hint_text("О чём напомнить"),
            );
            ui.add(
                egui::TextEdit::multiline(&mut self.r_note)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .hint_text("Пояснение (необязательно)"),
            );
            ui.horizontal(|ui| {
                ui.label(RichText::new("Когда:").color(MUTED));
                ui.add(
                    egui::TextEdit::singleline(&mut self.r_when)
                        .desired_width(200.0)
                        .hint_text("ГГГГ-ММ-ДД ЧЧ:ММ или +30m"),
                );
            });
            ui.horizontal_wrapped(|ui| {
                for (label, delta) in [
                    ("+10 мин", ChronoDuration::minutes(10)),
                    ("+1 час", ChronoDuration::hours(1)),
                    ("+1 день", ChronoDuration::days(1)),
                ] {
                    if pill_button(ui, label).clicked() {
                        self.r_when = (Local::now() + delta).format(DATE_FMT).to_string();
                    }
                }
                if pill_button(ui, "Завтра 09:00").clicked() {
                    self.r_when = (Local::now() + ChronoDuration::days(1)).format("%Y-%m-%d 09:00").to_string();
                }
            });
            ui.label(
                RichText::new("Можно ввести дату вручную или таймер: +30m (минуты), +2h (часы), +3d (дни).")
                    .size(12.0)
                    .color(MUTED),
            );

            let can = !self.r_title.trim().is_empty();
            if ui.add_enabled_ui(can, |ui| accent_button(ui, "Добавить напоминание")).inner.clicked() {
                match parse_when(&self.r_when) {
                    Ok(when) if when > Local::now() => {
                        g.store.next_id += 1;
                        let id = g.store.next_id;
                        g.store.reminders.push(Reminder {
                            id,
                            title: self.r_title.trim().to_string(),
                            note: self.r_note.trim().to_string(),
                            when,
                            fired: false,
                        });
                        self.r_title.clear();
                        self.r_note.clear();
                        self.r_when = default_when();
                        self.r_error.clear();
                        changed = true;
                    }
                    Ok(_) => self.r_error = "Это время уже прошло. Выберите момент в будущем.".to_string(),
                    Err(e) => self.r_error = e,
                }
            }
            if !self.r_error.is_empty() {
                ui.label(RichText::new(self.r_error.as_str()).color(RED));
            }
        });

        let mut list: Vec<Reminder> = g.store.reminders.clone();
        list.sort_by_key(|r| (r.fired, r.when));
        let mut delete: Option<u32> = None;
        let now = Local::now();

        for r in &list {
            card(ui, |ui| {
                let title_color = if r.fired { MUTED } else { LINK };
                ui.label(RichText::new(r.title.as_str()).size(20.0).color(title_color));
                if !r.note.is_empty() {
                    ui.label(RichText::new(r.note.as_str()).size(14.0).color(TEXT));
                }
                let status = if r.fired {
                    "сработало".to_string()
                } else {
                    format!("через {}", fmt_remaining(r.when - now))
                };
                ui.label(RichText::new(format!("{} · {status}", fmt_when(&r.when))).size(14.0).color(MUTED));
                if pill_button(ui, "Удалить").clicked() {
                    delete = Some(r.id);
                }
            });
        }
        if list.is_empty() {
            ui.label(RichText::new("Напоминаний нет.").color(MUTED));
        }
        if list.iter().any(|r| r.fired) && pill_button(ui, "Убрать сработавшие").clicked() {
            g.store.reminders.retain(|r| !r.fired);
            changed = true;
        }

        if let Some(id) = delete {
            g.store.reminders.retain(|r| r.id != id);
            changed = true;
        }
        if changed {
            save(&mut g);
        }
    }

    // ── настройки ──

    fn settings_ui(&mut self, ui: &mut egui::Ui) {
        header(ui, "Настройки", "Работа программы в фоне и проверка уведомлений.");

        card(ui, |ui| {
            ui.label(RichText::new("Уведомления").size(13.0).color(LINK));
            ui.label(
                RichText::new(
                    "Напоминания срабатывают, только пока программа запущена. Закрытие окна останавливает их, \
                     поэтому окно лучше сворачивать. Напоминания, которые наступили, пока программа была закрыта, \
                     придут при следующем запуске.",
                )
                .color(TEXT),
            );
            if pill_button(ui, "Проверить уведомление").clicked() {
                send_notification(APP_NAME, "Уведомления работают!");
            }
        });

        card(ui, |ui| {
            ui.label(RichText::new("Автозапуск").size(13.0).color(LINK));
            ui.label(
                RichText::new("Запускать Vault свёрнутым при входе в Windows, чтобы напоминания работали всегда.")
                    .color(TEXT),
            );
            let label = if self.autostart { "Выключить автозапуск" } else { "Включить автозапуск" };
            if pill_button(ui, label).clicked() {
                let want = !self.autostart;
                if set_autostart(want) {
                    self.autostart = want;
                    self.settings_msg.clear();
                } else {
                    self.settings_msg = if cfg!(windows) {
                        "Не удалось изменить автозапуск.".to_string()
                    } else {
                        "Автозапуск поддерживается только в Windows.".to_string()
                    };
                }
            }
            ui.label(
                RichText::new(if self.autostart { "Сейчас: включён" } else { "Сейчас: выключен" })
                    .size(13.0)
                    .color(MUTED),
            );
            if !self.settings_msg.is_empty() {
                ui.label(RichText::new(self.settings_msg.as_str()).color(RED));
            }
        });

        card(ui, |ui| {
            ui.label(RichText::new("Файл данных").size(13.0).color(LINK));
            let path = data_path().display().to_string();
            ui.label(RichText::new(path.as_str()).color(TEXT));
            ui.label(
                RichText::new("Данные хранятся открытым текстом (JSON). Не держите здесь то, что нельзя показывать другим.")
                    .size(13.0)
                    .color(MUTED),
            );
            copy_button(ui, &path);
        });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Обновляем окно раз в секунду, чтобы шли обратные отсчёты.
        ctx.request_repaint_after(Duration::from_secs(1));

        if self.start_minimized {
            self.start_minimized = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }

        self.sidebar(ctx);
        self.top_bar(ctx);

        egui::CentralPanel::default()
            .frame(Frame::new().fill(BG).inner_margin(Margin::symmetric(32, 16)))
            .show(ctx, |ui| {
                ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.set_max_width(780.0);
                    self.banners_ui(ui);
                    match self.tool {
                        Tool::Home => self.home_ui(ui),
                        Tool::Data => self.data_ui(ui),
                        Tool::Reminders => self.reminders_ui(ui),
                        Tool::Settings => self.settings_ui(ui),
                    }
                });
            });
    }
}

fn main() -> eframe::Result<()> {
    let minimized = std::env::args().any(|a| a == "--minimized");
    let shared: SharedRef = Arc::new(Mutex::new(Shared::load()));

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 760.0])
            .with_min_inner_size([860.0, 560.0])
            .with_title(APP_NAME),
        ..Default::default()
    };
    eframe::run_native(
        APP_NAME,
        options,
        Box::new(move |cc| {
            setup_style(&cc.egui_ctx);
            spawn_watcher(shared.clone(), cc.egui_ctx.clone());
            Ok(Box::new(App::new(shared, minimized)))
        }),
    )
}

// ───────────────────────── Тесты ─────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_timer() {
        let t = parse_when("+30m").unwrap();
        let diff = (t - Local::now()).num_minutes();
        assert!((29..=30).contains(&diff));
    }

    #[test]
    fn parse_date() {
        let t = parse_when("2030-01-02 03:04").unwrap();
        assert_eq!(fmt_when(&t), "2030-01-02 03:04");
    }

    #[test]
    fn parse_errors() {
        assert!(parse_when("завтра").is_err());
        assert!(parse_when("+5x").is_err());
        assert!(parse_when("+m").is_err());
    }

    #[test]
    fn remaining() {
        assert_eq!(fmt_remaining(ChronoDuration::seconds(0)), "сейчас");
        assert_eq!(fmt_remaining(ChronoDuration::minutes(5)), "5 мин");
        assert_eq!(fmt_remaining(ChronoDuration::minutes(90)), "1 ч 30 мин");
        assert_eq!(fmt_remaining(ChronoDuration::hours(50)), "2 д 2 ч");
    }
}
