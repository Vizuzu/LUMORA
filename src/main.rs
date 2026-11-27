// LUMORA: личные данные и напоминания.
// Запуск: cargo run --release

#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

use chrono::{
    DateTime, Datelike, Duration as ChronoDuration, Local, NaiveDateTime, TimeZone, Timelike,
};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Layout,
    Margin, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, Vec2,
};
use notify_rust::Notification;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

const APP_NAME: &str = "LUMORA";
const APP_VERSION: &str = "1.2.0";

// ───────────────────────── Цвета ─────────────────────────

const BG: Color32 = Color32::from_rgb(7, 7, 8);
const PANEL: Color32 = Color32::from_rgb(15, 15, 17);
const CARD: Color32 = Color32::from_rgb(19, 19, 22);
const CARD_HOVER: Color32 = Color32::from_rgb(27, 27, 31);
const FIELD: Color32 = Color32::from_rgb(23, 23, 27);
const BORDER: Color32 = Color32::from_rgb(36, 36, 42);
const BORDER_HOVER: Color32 = Color32::from_rgb(78, 78, 88);
const TEXT: Color32 = Color32::from_rgb(243, 243, 246);
const MUTED: Color32 = Color32::from_rgb(146, 146, 156);
const FAINT: Color32 = Color32::from_rgb(92, 92, 102);
const ACCENT: Color32 = Color32::from_rgb(240, 240, 244);
const DANGER: Color32 = Color32::from_rgb(232, 106, 106);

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

fn appdata_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

static DATA_FILE: OnceLock<PathBuf> = OnceLock::new();

fn data_path() -> PathBuf {
    DATA_FILE.get_or_init(select_data_path).clone()
}

fn is_writable_dir(dir: &std::path::Path) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(".lumora-write-test");
    let ok = std::fs::write(&probe, b"ok").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

/// Основное место — рядом с программой (портативный режим).
/// Если папка программы недоступна для записи, используем %APPDATA%\LUMORA.
fn select_data_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if is_writable_dir(dir) {
                return dir.join("lumora.json");
            }
        }
    }
    appdata_dir().join(APP_NAME).join("lumora.json")
}

/// Старые места хранения: переносим записи, чтобы ничего не потерялось.
fn legacy_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            paths.push(dir.join("lumora.json"));
        }
    }
    paths.push(appdata_dir().join(APP_NAME).join("lumora.json"));
    paths.push(appdata_dir().join("Vault").join("vault.json"));
    paths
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

impl Shared {
    fn load() -> Self {
        let path = data_path();
        let mut error = None;
        let mut migrated = false;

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
            Err(_) => {
                let mut found = None;
                for p in legacy_paths() {
                    if p == path {
                        continue;
                    }
                    if let Ok(text) = std::fs::read_to_string(&p) {
                        if let Ok(s) = serde_json::from_str::<Store>(&text) {
                            found = Some(s);
                            break;
                        }
                    }
                }
                match found {
                    Some(s) => {
                        migrated = true;
                        s
                    }
                    None => Store::default(),
                }
            }
        };

        let mut shared = Shared {
            store,
            alerts: Vec::new(),
            error,
        };
        if migrated {
            save(&mut shared);
        }
        shared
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
        let n: i64 = num
            .parse()
            .map_err(|_| "Неверное число в таймере".to_string())?;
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

/// Короткая дата для плитки напоминания: "31 дек 2026, 18:30".
fn fmt_short(d: &DateTime<Local>) -> String {
    const MONTHS: [&str; 12] = [
        "янв", "фев", "мар", "апр", "май", "июн", "июл", "авг", "сен", "окт", "ноя", "дек",
    ];
    let m = MONTHS[(d.month0() as usize).min(11)];
    format!(
        "{} {} {}, {:02}:{:02}",
        d.day(),
        m,
        d.year(),
        d.hour(),
        d.minute()
    )
}

/// Полная дата для подробностей: "31 декабря 2026, 18:30".
fn fmt_full(d: &DateTime<Local>) -> String {
    const MONTHS: [&str; 12] = [
        "января",
        "февраля",
        "марта",
        "апреля",
        "мая",
        "июня",
        "июля",
        "августа",
        "сентября",
        "октября",
        "ноября",
        "декабря",
    ];
    let m = MONTHS[(d.month0() as usize).min(11)];
    format!(
        "{} {} {}, {:02}:{:02}",
        d.day(),
        m,
        d.year(),
        d.hour(),
        d.minute()
    )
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
                    format!(
                        "Запланировано на {} (пропущено, пока программа была закрыта)",
                        fmt_when(&r.when)
                    )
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
    // Убираем запись старого имени, чтобы не запускались две копии.
    let _ = reg_run(&["delete", RUN_KEY, "/v", "Vault", "/f"]);
    if on {
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        let cmd = format!("\"{}\" --minimized", exe.display());
        reg_run(&[
            "add", RUN_KEY, "/v", APP_NAME, "/t", "REG_SZ", "/d", cmd.as_str(), "/f",
        ])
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

// ───────────────────────── Стиль и мелкие помощники ─────────────────────────

fn setup_style(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.extreme_bg_color = FIELD;
    v.faint_bg_color = CARD;
    v.window_stroke = Stroke::new(1.0_f32, BORDER);
    v.selection.bg_fill = Color32::from_rgb(60, 60, 70);
    v.selection.stroke = Stroke::new(1.0_f32, TEXT);

    let r = CornerRadius::same(6);
    v.widgets.noninteractive.corner_radius = r;
    v.widgets.inactive.corner_radius = r;
    v.widgets.hovered.corner_radius = r;
    v.widgets.active.corner_radius = r;
    v.widgets.inactive.bg_fill = FIELD;
    v.widgets.hovered.bg_fill = CARD_HOVER;
    v.widgets.active.bg_fill = CARD_HOVER;
    v.widgets.inactive.weak_bg_fill = FIELD;
    v.widgets.hovered.weak_bg_fill = CARD_HOVER;
    v.widgets.active.weak_bg_fill = CARD_HOVER;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_HOVER);
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, BORDER_HOVER);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    ctx.set_visuals(v);

    ctx.style_mut(|s| {
        s.spacing.item_spacing = Vec2::new(10.0, 10.0);
        s.spacing.button_padding = Vec2::new(14.0, 8.0);
        s.spacing.interact_size.y = 34.0;
    });
}

fn paint_tracked(
    p: &egui::Painter,
    center: Pos2,
    text: &str,
    size: f32,
    tracking: f32,
    color: Color32,
) {
    let font = FontId::proportional(size);
    let galleys: Vec<_> = text
        .chars()
        .map(|ch| p.layout_no_wrap(ch.to_string(), font.clone(), color))
        .collect();
    let total: f32 = galleys.iter().map(|g| g.size().x).sum::<f32>()
        + tracking * (galleys.len().saturating_sub(1)) as f32;
    let mut x = center.x - total / 2.0;
    for g in galleys {
        let w = g.size().x;
        let h = g.size().y;
        p.galley(pos2(x, center.y - h / 2.0), g, color);
        x += w + tracking;
    }
}

fn dialog_header(ui: &mut egui::Ui, caption: &str, title: &str) -> bool {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 50.0), Sense::hover());
    let p = ui.painter().clone();
    p.text(
        pos2(rect.left(), rect.top() + 4.0),
        Align2::LEFT_TOP,
        caption,
        FontId::proportional(9.5),
        FAINT,
    );
    p.with_clip_rect(Rect::from_min_max(
        pos2(rect.left(), rect.top()),
        pos2(rect.right() - 40.0, rect.bottom()),
    ))
    .text(
        pos2(rect.left(), rect.top() + 19.0),
        Align2::LEFT_TOP,
        title,
        FontId::proportional(20.0),
        TEXT,
    );

    let btn = Rect::from_center_size(
        pos2(rect.right() - 12.0, rect.top() + 14.0),
        Vec2::splat(28.0),
    );
    let resp = ui.interact(btn, ui.id().with(("dialog_close", caption)), Sense::click());
    if resp.hovered() {
        p.rect_filled(btn, CornerRadius::same(8), CARD_HOVER);
    }
    let c = btn.center();
    let col = if resp.hovered() { TEXT } else { MUTED };
    p.line_segment(
        [c + vec2(-4.0, -4.0), c + vec2(4.0, 4.0)],
        Stroke::new(1.3_f32, col),
    );
    p.line_segment(
        [c + vec2(4.0, -4.0), c + vec2(-4.0, 4.0)],
        Stroke::new(1.3_f32, col),
    );
    ui.add_space(12.0);
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

fn dialog(ctx: &egui::Context, id: &str, width: f32, add: impl FnOnce(&mut egui::Ui)) {
    egui::Window::new(id)
        .id(Id::new(("lumora_dialog", id)))
        .title_bar(false)
        .resizable(false)
        .collapsible(false)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .min_width(width)
        .max_width(width)
        .frame(
            Frame::new()
                .fill(PANEL)
                .corner_radius(CornerRadius::same(16))
                .inner_margin(Margin::same(22))
                .stroke(Stroke::new(1.0_f32, BORDER)),
        )
        .show(ctx, add);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BtnKind {
    Primary,
    Ghost,
    Danger,
}

fn text_width(ui: &egui::Ui, text: &str, size: f32) -> f32 {
    ui.painter()
        .layout_no_wrap(text.to_string(), FontId::proportional(size), TEXT)
        .size()
        .x
}

fn button(ui: &mut egui::Ui, text: &str, kind: BtnKind) -> egui::Response {
    let font = FontId::proportional(13.0);
    let w = (text_width(ui, text, 13.0) + 34.0).max(74.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
    let hover = resp.hovered();
    let p = ui.painter();
    let (fill, col) = match kind {
        BtnKind::Primary => (
            if hover { Color32::WHITE } else { ACCENT },
            Color32::from_rgb(10, 10, 12),
        ),
        BtnKind::Ghost => (
            if hover { CARD_HOVER } else { PANEL },
            if hover { TEXT } else { MUTED },
        ),
        BtnKind::Danger => (
            if hover {
                Color32::from_rgb(42, 22, 24)
            } else {
                PANEL
            },
            DANGER,
        ),
    };
    match kind {
        BtnKind::Primary => {
            p.rect_filled(rect, CornerRadius::same(9), fill);
        }
        _ => {
            p.rect_filled(
                rect,
                CornerRadius::same(9),
                if hover { BORDER_HOVER } else { BORDER },
            );
            p.rect_filled(rect.shrink(1.0), CornerRadius::same(8), fill);
        }
    }
    p.text(rect.center(), Align2::CENTER_CENTER, text, font, col);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn chip(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let w = text_width(ui, text, 11.0) + 24.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 27.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(
        rect,
        CornerRadius::same(14),
        if resp.hovered() { CARD_HOVER } else { FIELD },
    );
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(11.0),
        if resp.hovered() { TEXT } else { MUTED },
    );
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn caption(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(9.5).color(FAINT));
}

fn check_row(ui: &mut egui::Ui, checked: &mut bool, text: &str) -> egui::Response {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 26.0), Sense::click());
    let p = ui.painter();
    let hover = resp.hovered();
    let box_rect = Rect::from_center_size(
        pos2(rect.left() + 8.0, rect.center().y),
        Vec2::splat(15.0),
    );
    p.rect_filled(
        box_rect,
        CornerRadius::same(4),
        if hover { BORDER_HOVER } else { BORDER },
    );
    p.rect_filled(
        box_rect.shrink(1.0),
        CornerRadius::same(3),
        if *checked {
            ACCENT
        } else if hover {
            CARD_HOVER
        } else {
            FIELD
        },
    );
    if *checked {
        let c = box_rect.center();
        p.line_segment(
            [pos2(c.x - 3.0, c.y), pos2(c.x - 0.8, c.y + 2.4)],
            Stroke::new(1.5_f32, BG),
        );
        p.line_segment(
            [pos2(c.x - 0.8, c.y + 2.4), pos2(c.x + 3.6, c.y - 2.6)],
            Stroke::new(1.5_f32, BG),
        );
    }
    p.text(
        pos2(rect.left() + 25.0, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(12.0),
        if hover { TEXT } else { MUTED },
    );
    if resp.clicked() {
        *checked = !*checked;
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn note_box(ui: &mut egui::Ui, text: &str) {
    Frame::new()
        .fill(CARD)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(text).size(13.0).color(MUTED));
        });
}

// ───────────────────────── Приложение ─────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
enum Overlay {
    None,
    Add,
    DataForm,
    DataView,
    ReminderForm,
    ReminderView,
    Settings,
}

struct App {
    shared: SharedRef,
    start_minimized: bool,
    overlay: Overlay,
    overlay_id: u32,

    d_title: String,
    d_value: String,
    d_secret: bool,
    d_edit: Option<u32>,
    d_error: String,

    r_title: String,
    r_note: String,
    r_when: String,
    r_error: String,

    revealed: HashSet<u32>,
    copied: bool,
    autostart: bool,
    settings_msg: String,
}

fn default_when() -> String {
    (Local::now() + ChronoDuration::hours(1))
        .format(DATE_FMT)
        .to_string()
}

impl App {
    fn new(shared: SharedRef, start_minimized: bool) -> Self {
        App {
            shared,
            start_minimized,
            overlay: Overlay::None,
            overlay_id: 0,

            d_title: String::new(),
            d_value: String::new(),
            d_secret: false,
            d_edit: None,
            d_error: String::new(),

            r_title: String::new(),
            r_note: String::new(),
            r_when: default_when(),
            r_error: String::new(),

            revealed: HashSet::new(),
            copied: false,
            autostart: autostart_enabled(),
            settings_msg: String::new(),
        }
    }

    // ── шапка ──

    fn header(&mut self, ctx: &egui::Context) {
        let mut minimize = false;
        let mut maximize = false;
        let mut close = false;

        egui::TopBottomPanel::top("header")
            .exact_height(112.0)
            .frame(Frame::new().fill(BG).inner_margin(Margin::symmetric(40, 0)))
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                let p = ui.painter().clone();

                // Перетаскивание окна за свободную часть шапки.
                let drag_rect =
                    Rect::from_min_max(rect.min, pos2(rect.right() - 224.0, rect.bottom()));
                let drag = ui.interact(drag_rect, Id::new("title_drag"), Sense::click_and_drag());
                if drag.dragged() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                if drag.double_clicked() {
                    maximize = true;
                }
                drag.on_hover_cursor(CursorIcon::Grab);

                paint_tracked(
                    &p,
                    pos2(rect.center().x, rect.top() + 50.0),
                    APP_NAME,
                    31.0,
                    7.0,
                    TEXT,
                );

                p.text(
                    pos2(rect.left(), rect.top() + 49.0),
                    Align2::LEFT_CENTER,
                    format!("v{APP_VERSION}"),
                    FontId::proportional(10.0),
                    FAINT,
                );

                let btn = Rect::from_center_size(
                    pos2(rect.right() - 160.0, rect.top() + 49.0),
                    vec2(96.0, 30.0),
                );
                let resp = ui.interact(btn, Id::new("open_settings"), Sense::click());
                if resp.hovered() {
                    p.rect_filled(btn, CornerRadius::same(15), CARD);
                }
                p.text(
                    btn.center(),
                    Align2::CENTER_CENTER,
                    "Настройки",
                    FontId::proportional(12.0),
                    if resp.hovered() { TEXT } else { MUTED },
                );
                if resp.clicked() {
                    self.settings_msg.clear();
                    self.overlay = Overlay::Settings;
                }
                resp.on_hover_cursor(CursorIcon::PointingHand);

                let y = rect.top() + 49.0;
                if window_button(ui, &p, pos2(rect.right() - 84.0, y), 0) {
                    minimize = true;
                }
                if window_button(ui, &p, pos2(rect.right() - 50.0, y), 1) {
                    maximize = true;
                }
                if window_button(ui, &p, pos2(rect.right() - 16.0, y), 2) {
                    close = true;
                }

                p.line_segment(
                    [
                        pos2(rect.left(), rect.bottom() - 1.0),
                        pos2(rect.right(), rect.bottom() - 1.0),
                    ],
                    Stroke::new(1.0_f32, BORDER),
                );
            });

        if minimize {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        if maximize {
            let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
        }
        if close {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    // ── колонки ──

    fn data_column(&mut self, ui: &mut egui::Ui, entries: &[Entry]) {
        if column_header(ui, "ДАННЫЕ", entries.len(), "data_add") {
            self.start_data_form(None);
        }
        ui.add_space(2.0);

        let height = ui.available_height().max(80.0);
        ScrollArea::vertical()
            .id_salt("lumora_data_scroll")
            .auto_shrink([false, false])
            .max_height(height)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if entries.is_empty() {
                    if add_tile(ui).clicked() {
                        self.overlay = Overlay::Add;
                    }
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("Добавьте данные или напоминание")
                            .size(11.0)
                            .color(FAINT),
                    );
                }
                for e in entries {
                    if data_card(ui, &e.title).clicked() {
                        self.overlay_id = e.id;
                        self.overlay = Overlay::DataView;
                        self.copied = false;
                    }
                    ui.add_space(8.0);
                }
            });
    }

    fn reminder_column(&mut self, ui: &mut egui::Ui, reminders: &[Reminder]) {
        if column_header(ui, "НАПОМИНАНИЯ", reminders.len(), "reminders_add") {
            self.start_reminder_form();
        }
        ui.add_space(2.0);

        let height = ui.available_height().max(80.0);
        ScrollArea::vertical()
            .id_salt("lumora_reminders_scroll")
            .auto_shrink([false, false])
            .max_height(height)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if reminders.is_empty() {
                    ui.add_space(14.0);
                    ui.label(RichText::new("Пока нет напоминаний").size(12.0).color(FAINT));
                }
                for r in reminders {
                    if reminder_card(ui, r).clicked() {
                        self.overlay_id = r.id;
                        self.overlay = Overlay::ReminderView;
                    }
                    ui.add_space(8.0);
                }
            });
    }

    // ── открытие форм ──

    fn start_data_form(&mut self, id: Option<u32>) {
        let existing = if let Some(id) = id {
            let g = lock(&self.shared);
            g.store.entries.iter().find(|e| e.id == id).cloned()
        } else {
            None
        };
        match existing {
            Some(e) => {
                self.d_title = e.title;
                self.d_value = e.value;
                self.d_secret = e.secret;
                self.d_edit = Some(e.id);
            }
            None => {
                self.d_title.clear();
                self.d_value.clear();
                self.d_secret = false;
                self.d_edit = None;
            }
        }
        self.d_error.clear();
        self.overlay = Overlay::DataForm;
    }

    fn start_reminder_form(&mut self) {
        self.r_title.clear();
        self.r_note.clear();
        self.r_when = default_when();
        self.r_error.clear();
        self.overlay = Overlay::ReminderForm;
    }

    // ── плашки ──

    fn banners_ui(&mut self, ui: &mut egui::Ui, error: &Option<String>, alerts: &[String]) {
        if let Some(err) = error {
            let mut close = false;
            Frame::new()
                .fill(CARD)
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::symmetric(16, 12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new("ОШИБКА").size(9.5).color(DANGER));
                    ui.add_space(2.0);
                    ui.label(RichText::new(err).size(12.5).color(TEXT));
                    ui.add_space(8.0);
                    if button(ui, "Закрыть", BtnKind::Ghost).clicked() {
                        close = true;
                    }
                });
            if close {
                lock(&self.shared).error = None;
            }
            ui.add_space(12.0);
        }

        if !alerts.is_empty() {
            let mut clear = false;
            Frame::new()
                .fill(CARD)
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::symmetric(16, 12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new("СРАБОТАЛИ НАПОМИНАНИЯ")
                            .size(9.5)
                            .color(MUTED),
                    );
                    ui.add_space(4.0);
                    for a in alerts {
                        ui.label(RichText::new(a).size(14.0).color(TEXT));
                    }
                    ui.add_space(8.0);
                    if button(ui, "Понятно", BtnKind::Ghost).clicked() {
                        clear = true;
                    }
                });
            if clear {
                lock(&self.shared).alerts.clear();
            }
            ui.add_space(12.0);
        }
    }

    // ── диалоги ──

    fn overlays(&mut self, ctx: &egui::Context, entries: &[Entry], reminders: &[Reminder]) {
        match self.overlay {
            Overlay::None => {}
            Overlay::Add => self.add_dialog(ctx),
            Overlay::DataForm => self.data_form(ctx),
            Overlay::DataView => self.data_view(ctx, entries),
            Overlay::ReminderForm => self.reminder_form(ctx),
            Overlay::ReminderView => self.reminder_view(ctx, reminders),
            Overlay::Settings => self.settings_dialog(ctx),
        }
    }

    fn add_dialog(&mut self, ctx: &egui::Context) {
        let mut close = false;
        dialog(ctx, "add_choice", 400.0, |ui| {
            if dialog_header(ui, "ДОБАВИТЬ", "Что добавить?") {
                close = true;
            }
            if choice_row(ui, "Данные", "Пароль, номер, заметка") {
                self.start_data_form(None);
            }
            ui.add_space(8.0);
            if choice_row(ui, "Напоминание", "Дата и время события") {
                self.start_reminder_form();
            }
            ui.add_space(8.0);
            if button(ui, "Отмена", BtnKind::Ghost).clicked() {
                close = true;
            }
        });
        if close {
            self.overlay = Overlay::None;
        }
    }

    fn data_form(&mut self, ctx: &egui::Context) {
        let editing = self.d_edit.is_some();
        let mut close = false;
        let mut submit = false;

        dialog(ctx, "data_form", 440.0, |ui| {
            if dialog_header(
                ui,
                "ДАННЫЕ",
                if editing {
                    "Изменить запись"
                } else {
                    "Новая запись"
                },
            ) {
                close = true;
            }

            ui.label(RichText::new("Название").size(11.0).color(MUTED));
            ui.add_space(3.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.d_title)
                    .desired_width(f32::INFINITY)
                    .hint_text("Например: Паспорт"),
            );
            ui.add_space(10.0);

            ui.label(RichText::new("Значение").size(11.0).color(MUTED));
            ui.add_space(3.0);
            ui.add(
                egui::TextEdit::multiline(&mut self.d_value)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY)
                    .hint_text("Текст, номер или пароль"),
            );
            ui.add_space(10.0);

            check_row(ui, &mut self.d_secret, "Скрывать значение");

            if !self.d_error.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new(self.d_error.as_str()).size(12.0).color(DANGER));
            }

            ui.add_space(16.0);
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if button(ui, if editing { "Сохранить" } else { "Добавить" }, BtnKind::Primary)
                        .clicked()
                    {
                        submit = true;
                    }
                    ui.add_space(4.0);
                    if button(ui, "Отмена", BtnKind::Ghost).clicked() {
                        close = true;
                    }
                });
            });
        });

        if close {
            self.overlay = Overlay::None;
        }
        if submit {
            let title = self.d_title.trim().to_string();
            if title.is_empty() {
                self.d_error = "Введите название".to_string();
            } else {
                let value = self.d_value.clone();
                let secret = self.d_secret;
                let edit = self.d_edit;
                let mut g = lock(&self.shared);
                if let Some(id) = edit {
                    if let Some(e) = g.store.entries.iter_mut().find(|e| e.id == id) {
                        e.title = title;
                        e.value = value;
                        e.secret = secret;
                    }
                } else {
                    g.store.next_id += 1;
                    let id = g.store.next_id;
                    g.store.entries.push(Entry {
                        id,
                        title,
                        value,
                        secret,
                    });
                }
                save(&mut g);
                drop(g);
                self.overlay = Overlay::None;
                self.d_error.clear();
            }
        }
    }

    fn data_view(&mut self, ctx: &egui::Context, entries: &[Entry]) {
        let Some(entry) = entries.iter().find(|e| e.id == self.overlay_id).cloned() else {
            self.overlay = Overlay::None;
            return;
        };
        let id = entry.id;
        let hidden = entry.secret && !self.revealed.contains(&id);
        let shown_value = if hidden {
            "••••••••••••••••".to_string()
        } else {
            entry.value.clone()
        };

        let mut close = false;
        let mut edit = false;
        let mut delete = false;

        dialog(ctx, "data_view", 460.0, |ui| {
            if dialog_header(ui, "ДАННЫЕ", &entry.title) {
                close = true;
            }

            Frame::new()
                .fill(CARD)
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        egui::Label::new(
                            RichText::new(shown_value.as_str()).size(13.5).color(TEXT),
                        )
                        .selectable(true),
                    );
                });

            if entry.secret {
                ui.add_space(8.0);
                if button(
                    ui,
                    if hidden { "Показать" } else { "Скрыть" },
                    BtnKind::Ghost,
                )
                .clicked()
                {
                    if hidden {
                        self.revealed.insert(id);
                    } else {
                        self.revealed.remove(&id);
                    }
                }
            }

            if !self.copied {
                ui.add_space(2.0);
            }
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if button(ui, "Удалить", BtnKind::Danger).clicked() {
                    delete = true;
                }
                if button(ui, "Изменить", BtnKind::Ghost).clicked() {
                    edit = true;
                }
                if button(ui, "Копировать", BtnKind::Primary).clicked() {
                    ui.ctx().copy_text(entry.value.clone());
                    self.copied = true;
                }
                if self.copied {
                    ui.label(RichText::new("Скопировано").size(11.0).color(FAINT));
                }
            });
        });

        if edit {
            self.start_data_form(Some(id));
        }
        if delete {
            let mut g = lock(&self.shared);
            g.store.entries.retain(|e| e.id != id);
            save(&mut g);
            drop(g);
            self.revealed.remove(&id);
            self.overlay = Overlay::None;
        }
        if close {
            self.overlay = Overlay::None;
        }
    }

    fn reminder_form(&mut self, ctx: &egui::Context) {
        let mut close = false;
        let mut create = false;

        dialog(ctx, "reminder_form", 440.0, |ui| {
            if dialog_header(ui, "НАПОМИНАНИЕ", "Новое напоминание") {
                close = true;
            }

            ui.label(RichText::new("О чём напомнить").size(11.0).color(MUTED));
            ui.add_space(3.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.r_title)
                    .desired_width(f32::INFINITY)
                    .hint_text("Название напоминания"),
            );
            ui.add_space(10.0);

            ui.label(RichText::new("Когда").size(11.0).color(MUTED));
            ui.add_space(3.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.r_when)
                    .desired_width(f32::INFINITY)
                    .hint_text("2026-12-31 18:30 или +30m"),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if chip(ui, "+10 мин").clicked() {
                    self.r_when = (Local::now() + ChronoDuration::minutes(10))
                        .format(DATE_FMT)
                        .to_string();
                }
                if chip(ui, "+1 час").clicked() {
                    self.r_when = (Local::now() + ChronoDuration::hours(1))
                        .format(DATE_FMT)
                        .to_string();
                }
                if chip(ui, "+1 день").clicked() {
                    self.r_when = (Local::now() + ChronoDuration::days(1))
                        .format(DATE_FMT)
                        .to_string();
                }
                if chip(ui, "Завтра 09:00").clicked() {
                    self.r_when = (Local::now() + ChronoDuration::days(1))
                        .format("%Y-%m-%d 09:00")
                        .to_string();
                }
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new("Можно ввести дату вручную или таймер: +30m, +2h, +3d.")
                    .size(10.5)
                    .color(FAINT),
            );
            ui.add_space(10.0);

            ui.label(RichText::new("Пояснение").size(11.0).color(MUTED));
            ui.add_space(3.0);
            ui.add(
                egui::TextEdit::multiline(&mut self.r_note)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .hint_text("Необязательно"),
            );

            if !self.r_error.is_empty() {
                ui.add_space(6.0);
                ui.label(RichText::new(self.r_error.as_str()).size(12.0).color(DANGER));
            }

            ui.add_space(16.0);
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if button(ui, "Создать", BtnKind::Primary).clicked() {
                        create = true;
                    }
                    ui.add_space(4.0);
                    if button(ui, "Отмена", BtnKind::Ghost).clicked() {
                        close = true;
                    }
                });
            });
        });

        if close {
            self.overlay = Overlay::None;
        }
        if create {
            let title = self.r_title.trim().to_string();
            if title.is_empty() {
                self.r_error = "Введите название".to_string();
            } else {
                match parse_when(&self.r_when) {
                    Ok(when) if when > Local::now() => {
                        let note = self.r_note.trim().to_string();
                        let mut g = lock(&self.shared);
                        g.store.next_id += 1;
                        let id = g.store.next_id;
                        g.store.reminders.push(Reminder {
                            id,
                            title,
                            note,
                            when,
                            fired: false,
                        });
                        save(&mut g);
                        drop(g);
                        self.overlay = Overlay::None;
                        self.r_error.clear();
                        self.r_title.clear();
                        self.r_note.clear();
                        self.r_when = default_when();
                    }
                    Ok(_) => {
                        self.r_error =
                            "Это время уже прошло. Выберите момент в будущем.".to_string()
                    }
                    Err(e) => self.r_error = e,
                }
            }
        }
    }

    fn reminder_view(&mut self, ctx: &egui::Context, reminders: &[Reminder]) {
        let Some(r) = reminders.iter().find(|r| r.id == self.overlay_id).cloned() else {
            self.overlay = Overlay::None;
            return;
        };
        let id = r.id;
        let status = if r.fired {
            "Сработало".to_string()
        } else {
            format!("Через {}", fmt_remaining(r.when - Local::now()))
        };

        let mut close = false;
        let mut delete = false;

        dialog(ctx, "reminder_view", 450.0, |ui| {
            if dialog_header(ui, "НАПОМИНАНИЕ", &r.title) {
                close = true;
            }

            Frame::new()
                .fill(CARD)
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(14, 11))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(fmt_full(&r.when)).size(14.0).color(TEXT));
                    ui.add_space(2.0);
                    ui.label(RichText::new(status.as_str()).size(11.0).color(MUTED));
                });

            if !r.note.trim().is_empty() {
                ui.add_space(8.0);
                note_box(ui, r.note.trim());
            }

            ui.add_space(16.0);
            ui.horizontal(|ui| {
                if button(ui, "Удалить", BtnKind::Danger).clicked() {
                    delete = true;
                }
                if button(ui, "Закрыть", BtnKind::Ghost).clicked() {
                    close = true;
                }
            });
        });

        if delete {
            let mut g = lock(&self.shared);
            g.store.reminders.retain(|r| r.id != id);
            save(&mut g);
            drop(g);
            self.overlay = Overlay::None;
        }
        if close {
            self.overlay = Overlay::None;
        }
    }

    fn settings_dialog(&mut self, ctx: &egui::Context) {
        let mut close = false;
        let path = data_path().display().to_string();

        dialog(ctx, "settings", 460.0, |ui| {
            if dialog_header(ui, "ПРОГРАММА", "Настройки") {
                close = true;
            }

            caption(ui, "УВЕДОМЛЕНИЯ");
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "Напоминания приходят, пока LUMORA запущена. Окно можно свернуть — \
                     проверка продолжится в фоне.",
                )
                .size(12.0)
                .color(MUTED),
            );
            ui.add_space(6.0);
            if button(ui, "Проверить уведомление", BtnKind::Ghost).clicked() {
                send_notification(APP_NAME, "Уведомления работают.");
                self.settings_msg = "Уведомление отправлено.".to_string();
            }

            ui.add_space(16.0);
            caption(ui, "АВТОЗАПУСК");
            ui.add_space(4.0);
            ui.label(
                RichText::new("Запускать LUMORA свёрнутой при входе в Windows.")
                    .size(12.0)
                    .color(MUTED),
            );
            ui.add_space(6.0);
            if button(
                ui,
                if self.autostart {
                    "Выключить автозапуск"
                } else {
                    "Включить автозапуск"
                },
                BtnKind::Ghost,
            )
            .clicked()
            {
                let want = !self.autostart;
                if set_autostart(want) {
                    self.autostart = want;
                    self.settings_msg = if want {
                        "Автозапуск включён.".to_string()
                    } else {
                        "Автозапуск выключен.".to_string()
                    };
                } else {
                    self.settings_msg = "Не удалось изменить автозапуск.".to_string();
                }
            }
            ui.add_space(4.0);
            ui.label(
                RichText::new(if self.autostart {
                    "Сейчас: включён"
                } else {
                    "Сейчас: выключен"
                })
                .size(10.5)
                .color(FAINT),
            );

            ui.add_space(16.0);
            caption(ui, "ФАЙЛ ДАННЫХ");
            ui.add_space(4.0);
            Frame::new()
                .fill(CARD)
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        egui::Label::new(RichText::new(path.as_str()).size(11.0).color(MUTED))
                            .selectable(true),
                    );
                });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if button(ui, "Открыть папку", BtnKind::Ghost).clicked() {
                    if let Some(dir) = data_path().parent() {
                        let _ = std::process::Command::new("explorer").arg(dir).spawn();
                    }
                }
                if button(ui, "Скопировать путь", BtnKind::Ghost).clicked() {
                    ui.ctx().copy_text(path.clone());
                    self.settings_msg = "Путь скопирован.".to_string();
                }
            });

            if !self.settings_msg.is_empty() {
                ui.add_space(10.0);
                ui.label(RichText::new(self.settings_msg.as_str()).size(11.0).color(MUTED));
            }

            ui.add_space(16.0);
            p_line(ui);
            ui.add_space(10.0);
            ui.label(
                RichText::new(format!("{APP_NAME} {APP_VERSION}"))
                    .size(11.0)
                    .color(FAINT),
            );
        });

        if close {
            self.overlay = Overlay::None;
        }
    }
}

fn p_line(ui: &mut egui::Ui) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 1.0), Sense::hover());
    ui.painter().line_segment(
        [rect.left_center(), rect.right_center()],
        Stroke::new(1.0_f32, BORDER),
    );
}

fn window_button(ui: &mut egui::Ui, p: &egui::Painter, center: Pos2, kind: u8) -> bool {
    let rect = Rect::from_center_size(center, vec2(30.0, 28.0));
    let resp = ui.interact(rect, Id::new(("window_button", kind)), Sense::click());
    let is_close = kind == 2;
    let hovered = resp.hovered();
    if hovered {
        p.rect_filled(
            rect,
            CornerRadius::same(7),
            if is_close {
                Color32::from_rgb(196, 43, 28)
            } else {
                CARD_HOVER
            },
        );
    }
    let col = if hovered { Color32::WHITE } else { MUTED };
    let c = rect.center();
    match kind {
        0 => {
            p.line_segment(
                [c + vec2(-5.0, 0.0), c + vec2(5.0, 0.0)],
                Stroke::new(1.2_f32, col),
            );
        }
        1 => {
            let r = Rect::from_center_size(c, Vec2::splat(9.0));
            p.rect_filled(r, CornerRadius::same(0), col);
            p.rect_filled(
                r.shrink(1.2),
                CornerRadius::same(0),
                if hovered { CARD_HOVER } else { BG },
            );
        }
        _ => {
            p.line_segment(
                [c + vec2(-4.5, -4.5), c + vec2(4.5, 4.5)],
                Stroke::new(1.2_f32, col),
            );
            p.line_segment(
                [c + vec2(4.5, -4.5), c + vec2(-4.5, 4.5)],
                Stroke::new(1.2_f32, col),
            );
        }
    }
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

// ───────────────────────── Плитки и заголовки колонок ─────────────────────────

fn column_header(ui: &mut egui::Ui, title: &str, count: usize, salt: &str) -> bool {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
    let p = ui.painter().clone();
    let font = FontId::proportional(10.5);
    p.text(
        pos2(rect.left(), rect.center().y),
        Align2::LEFT_CENTER,
        title,
        font.clone(),
        MUTED,
    );
    let title_w = p
        .layout_no_wrap(title.to_string(), font, MUTED)
        .size()
        .x;
    p.text(
        pos2(rect.left() + title_w + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        count.to_string(),
        FontId::proportional(10.0),
        FAINT,
    );

    let btn = Rect::from_center_size(
        pos2(rect.right() - 15.0, rect.center().y),
        Vec2::splat(30.0),
    );
    let resp = ui.interact(btn, ui.id().with(("column_add", salt)), Sense::click());
    if resp.hovered() {
        p.rect_filled(btn, CornerRadius::same(8), CARD_HOVER);
    }
    let c = btn.center();
    let col = if resp.hovered() { TEXT } else { MUTED };
    p.line_segment(
        [c + vec2(-6.0, 0.0), c + vec2(6.0, 0.0)],
        Stroke::new(1.4_f32, col),
    );
    p.line_segment(
        [c + vec2(0.0, -6.0), c + vec2(0.0, 6.0)],
        Stroke::new(1.4_f32, col),
    );

    ui.add_space(8.0);
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

fn add_tile(ui: &mut egui::Ui) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(58.0), Sense::click());
    let hover = resp.hovered();
    let p = ui.painter();
    p.rect_filled(
        rect,
        CornerRadius::same(13),
        if hover { BORDER_HOVER } else { BORDER },
    );
    p.rect_filled(
        rect.shrink(1.0),
        CornerRadius::same(12),
        if hover { CARD_HOVER } else { CARD },
    );
    let c = rect.center();
    let col = if hover { TEXT } else { MUTED };
    p.line_segment(
        [c + vec2(-9.0, 0.0), c + vec2(9.0, 0.0)],
        Stroke::new(1.6_f32, col),
    );
    p.line_segment(
        [c + vec2(0.0, -9.0), c + vec2(0.0, 9.0)],
        Stroke::new(1.6_f32, col),
    );
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn data_card(ui: &mut egui::Ui, title: &str) -> egui::Response {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 54.0), Sense::click());
    let hover = resp.hovered();
    let p = ui.painter();
    p.rect_filled(
        rect,
        CornerRadius::same(11),
        if hover { BORDER_HOVER } else { BORDER },
    );
    p.rect_filled(
        rect.shrink(1.0),
        CornerRadius::same(10),
        if hover { CARD_HOVER } else { CARD },
    );
    p.with_clip_rect(rect.shrink2(vec2(16.0, 0.0))).text(
        pos2(rect.left() + 16.0, rect.center().y),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(14.5),
        TEXT,
    );
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn reminder_card(ui: &mut egui::Ui, r: &Reminder) -> egui::Response {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 64.0), Sense::click());
    let hover = resp.hovered();
    let p = ui.painter();
    p.rect_filled(
        rect,
        CornerRadius::same(11),
        if hover { BORDER_HOVER } else { BORDER },
    );
    p.rect_filled(
        rect.shrink(1.0),
        CornerRadius::same(10),
        if hover { CARD_HOVER } else { CARD },
    );
    let clip = rect.shrink2(vec2(16.0, 0.0));
    p.with_clip_rect(clip).text(
        pos2(rect.left() + 16.0, rect.top() + 22.0),
        Align2::LEFT_CENTER,
        &r.title,
        FontId::proportional(14.5),
        if r.fired { MUTED } else { TEXT },
    );
    let date_color = if r.fired { FAINT } else { MUTED };
    let date = if r.fired {
        format!("{} · сработало", fmt_short(&r.when))
    } else {
        fmt_short(&r.when)
    };
    p.with_clip_rect(clip).text(
        pos2(rect.left() + 16.0, rect.top() + 44.0),
        Align2::LEFT_CENTER,
        date,
        FontId::proportional(11.0),
        date_color,
    );
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn choice_row(ui: &mut egui::Ui, title: &str, sub: &str) -> bool {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 64.0), Sense::click());
    let hover = resp.hovered();
    let p = ui.painter();
    p.rect_filled(
        rect,
        CornerRadius::same(11),
        if hover { BORDER_HOVER } else { BORDER },
    );
    p.rect_filled(
        rect.shrink(1.0),
        CornerRadius::same(10),
        if hover { CARD_HOVER } else { CARD },
    );
    p.text(
        pos2(rect.left() + 16.0, rect.top() + 23.0),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(14.5),
        TEXT,
    );
    p.text(
        pos2(rect.left() + 16.0, rect.top() + 44.0),
        Align2::LEFT_CENTER,
        sub,
        FontId::proportional(11.0),
        MUTED,
    );
    let c = pos2(rect.right() - 20.0, rect.center().y);
    let col = if hover { TEXT } else { FAINT };
    p.line_segment(
        [pos2(c.x - 3.0, c.y - 5.0), pos2(c.x + 2.0, c.y)],
        Stroke::new(1.4_f32, col),
    );
    p.line_segment(
        [pos2(c.x + 2.0, c.y), pos2(c.x - 3.0, c.y + 5.0)],
        Stroke::new(1.4_f32, col),
    );
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

// ───────────────────────── Приложение: кадр ─────────────────────────

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Обновляем окно раз в секунду, чтобы шли обратные отсчёты.
        ctx.request_repaint_after(Duration::from_secs(1));

        if self.start_minimized {
            self.start_minimized = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && self.overlay != Overlay::None {
            self.overlay = Overlay::None;
        }

        if self.overlay == Overlay::None {
            let (new_data, new_reminder) = ctx.input(|i| {
                (
                    i.modifiers.ctrl && i.key_pressed(egui::Key::N),
                    i.modifiers.ctrl && i.key_pressed(egui::Key::R),
                )
            });
            if new_data {
                self.start_data_form(None);
            }
            if new_reminder {
                self.start_reminder_form();
            }
        }

        let (entries, mut reminders, error, alerts) = {
            let g = lock(&self.shared);
            (
                g.store.entries.clone(),
                g.store.reminders.clone(),
                g.error.clone(),
                g.alerts.clone(),
            )
        };
        reminders.sort_by_key(|r| (r.fired, r.when));

        self.header(ctx);

        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(BG)
                    .inner_margin(Margin::symmetric(40, 24)),
            )
            .show(ctx, |ui| {
                self.banners_ui(ui, &error, &alerts);

                ui.spacing_mut().item_spacing.x = 26.0;
                ui.columns(2, |cols| {
                    self.data_column(&mut cols[0], &entries);
                    self.reminder_column(&mut cols[1], &reminders);
                });
            });

        self.overlays(ctx, &entries, &reminders);
    }
}

fn main() -> eframe::Result<()> {
    let minimized = std::env::args().any(|a| a == "--minimized");
    let shared: SharedRef = Arc::new(Mutex::new(Shared::load()));

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 780.0])
            .with_min_inner_size([900.0, 600.0])
            .with_decorations(false)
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

    #[test]
    fn short_and_full_dates() {
        let d = parse_when("2030-01-02 03:04").unwrap();
        assert_eq!(fmt_short(&d), "2 янв 2030, 03:04");
        assert_eq!(fmt_full(&d), "2 января 2030, 03:04");
    }
}
