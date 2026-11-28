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
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

const APP_NAME: &str = "LUMORA";
const APP_VERSION: &str = "1.4.0";

// ───────────────────────── Цвета ─────────────────────────

const BG: Color32 = Color32::from_rgb(7, 7, 8);
const PANEL: Color32 = Color32::from_rgb(15, 15, 17);
const CARD: Color32 = Color32::from_rgb(19, 19, 22);
const CARD_HOVER: Color32 = Color32::from_rgb(27, 27, 31);
const FIELD: Color32 = Color32::from_rgb(23, 23, 27);
const BORDER: Color32 = Color32::from_rgb(36, 36, 42);
const BORDER_HOVER: Color32 = Color32::from_rgb(78, 78, 88);
const TEXT_DEFAULT: Color32 = Color32::from_rgb(243, 243, 246);
const MUTED_DEFAULT: Color32 = Color32::from_rgb(146, 146, 156);
const FAINT_DEFAULT: Color32 = Color32::from_rgb(92, 92, 102);
const ACCENT: Color32 = Color32::from_rgb(240, 240, 244);
const DANGER: Color32 = Color32::from_rgb(232, 106, 106);

// ───────────────────────── Данные и хранение ─────────────────────────

#[derive(Serialize, Deserialize, Clone)]
struct Attachment {
    /// Имя, которое видит пользователь.
    name: String,
    /// Имя копии в папке lumora-files.
    file: String,
}

#[derive(Serialize, Deserialize, Clone)]
struct Category {
    id: u32,
    name: String,
}

#[derive(Serialize, Deserialize, Clone)]
struct Entry {
    id: u32,
    title: String,
    value: String,
    #[serde(default)]
    secret: bool,
    #[serde(default)]
    attachments: Vec<Attachment>,
    #[serde(default)]
    category_id: Option<u32>,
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
    categories: Vec<Category>,
    #[serde(default)]
    next_id: u32,
}

#[derive(Serialize, Deserialize, Clone)]
struct Settings {
    #[serde(default = "default_ui_scale")]
    ui_scale: f32,
    #[serde(default = "default_dialog_scale")]
    dialog_scale: f32,
    #[serde(default = "default_title_from")]
    title_from: [u8; 3],
    #[serde(default = "default_title_to")]
    title_to: [u8; 3],
    #[serde(default)]
    bg_gradient: bool,
    #[serde(default = "default_bg_from")]
    bg_from: [u8; 3],
    #[serde(default = "default_bg_to")]
    bg_to: [u8; 3],
    #[serde(default)]
    minimal: bool,
    #[serde(default)]
    btn_gradient: bool,
    #[serde(default = "default_btn_from")]
    btn_from: [u8; 3],
    #[serde(default = "default_btn_to")]
    btn_to: [u8; 3],
    #[serde(default)]
    text_gradient: bool,
    #[serde(default = "default_text_from")]
    text_from: [u8; 3],
    #[serde(default = "default_text_to")]
    text_to: [u8; 3],
}

fn default_ui_scale() -> f32 {
    1.0
}

fn default_dialog_scale() -> f32 {
    1.2
}

fn default_title_from() -> [u8; 3] {
    [243, 243, 246]
}

fn default_title_to() -> [u8; 3] {
    [139, 124, 255]
}

fn default_bg_from() -> [u8; 3] {
    [7, 7, 9]
}

fn default_bg_to() -> [u8; 3] {
    [23, 18, 40]
}

fn default_btn_from() -> [u8; 3] {
    [240, 240, 244]
}

fn default_btn_to() -> [u8; 3] {
    [139, 124, 255]
}

fn default_text_from() -> [u8; 3] {
    [243, 243, 246]
}

fn default_text_to() -> [u8; 3] {
    [180, 170, 255]
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            ui_scale: default_ui_scale(),
            dialog_scale: default_dialog_scale(),
            title_from: default_title_from(),
            title_to: default_title_to(),
            bg_gradient: false,
            bg_from: default_bg_from(),
            bg_to: default_bg_to(),
            minimal: false,
            btn_gradient: false,
            btn_from: default_btn_from(),
            btn_to: default_btn_to(),
            text_gradient: false,
            text_from: default_text_from(),
            text_to: default_text_to(),
        }
    }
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

fn settings_path() -> PathBuf {
    data_path().with_file_name("settings.json")
}

fn load_settings() -> Settings {
    let mut settings = std::fs::read_to_string(settings_path())
        .ok()
        .and_then(|text| serde_json::from_str::<Settings>(&text).ok())
        .unwrap_or_default();
    settings.ui_scale = settings.ui_scale.clamp(0.8, 1.3);
    settings.dialog_scale = settings.dialog_scale.clamp(0.9, 1.5);
    settings
}

/// Копии прикреплённых файлов лежат рядом с базой данных.
fn attachments_dir() -> PathBuf {
    data_path()
        .parent()
        .map(|dir| dir.join("lumora-files"))
        .unwrap_or_else(|| PathBuf::from("lumora-files"))
}

fn rgb(color: [u8; 3]) -> Color32 {
    Color32::from_rgb(color[0], color[1], color[2])
}

#[derive(Clone, Copy)]
struct Palette {
    text: Color32,
    muted: Color32,
    faint: Color32,
    text_from: Color32,
    text_to: Color32,
    text_gradient: bool,
    btn: Color32,
    btn_from: Color32,
    btn_to: Color32,
    btn_gradient: bool,
}

impl Default for Palette {
    fn default() -> Self {
        Palette {
            text: TEXT_DEFAULT,
            muted: MUTED_DEFAULT,
            faint: FAINT_DEFAULT,
            text_from: TEXT_DEFAULT,
            text_to: TEXT_DEFAULT,
            text_gradient: false,
            btn: ACCENT,
            btn_from: ACCENT,
            btn_to: ACCENT,
            btn_gradient: false,
        }
    }
}

impl Palette {
    fn from_settings(settings: &Settings) -> Self {
        if settings.minimal {
            return Palette::default();
        }
        let text_from = rgb(settings.text_from);
        let text_to = rgb(settings.text_to);
        let text = if settings.text_gradient {
            lerp_color(text_from, text_to, 0.5)
        } else {
            text_from
        };
        let btn_from = rgb(settings.btn_from);
        let btn_to = rgb(settings.btn_to);
        let btn = if settings.btn_gradient {
            lerp_color(btn_from, btn_to, 0.5)
        } else {
            btn_from
        };
        Palette {
            text,
            muted: lerp_color(text, BG, 0.55),
            faint: lerp_color(text, BG, 0.75),
            text_from,
            text_to,
            text_gradient: settings.text_gradient,
            btn,
            btn_from,
            btn_to,
            btn_gradient: settings.btn_gradient,
        }
    }
}

thread_local! {
    static PALETTE: std::cell::RefCell<Palette> =
        std::cell::RefCell::new(Palette::default());
}

fn palette() -> Palette {
    PALETTE.with(|p| *p.borrow())
}

fn set_palette(p: Palette) {
    PALETTE.with(|c| *c.borrow_mut() = p);
}

fn text_color() -> Color32 {
    palette().text
}

fn muted_color() -> Color32 {
    palette().muted
}

fn faint_color() -> Color32 {
    palette().faint
}

fn button_color() -> Color32 {
    palette().btn
}

fn button_from() -> Color32 {
    palette().btn_from
}

fn button_to() -> Color32 {
    palette().btn_to
}

fn button_gradient() -> bool {
    palette().btn_gradient
}

fn text_gradient() -> bool {
    palette().text_gradient
}

fn text_from() -> Color32 {
    palette().text_from
}

fn text_to() -> Color32 {
    palette().text_to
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

fn attachment_kind(name: &str) -> (&'static str, &'static str) {    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "ico" | "tif" | "tiff" => {
            ("IMG", "Изображение")
        }
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "flv" | "m4v" => ("VID", "Видео"),
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" => ("AUD", "Аудио"),
        "pdf" => ("PDF", "PDF"),
        "doc" | "docx" => ("DOC", "Документ"),
        "xls" | "xlsx" => ("XLS", "Таблица"),
        "zip" | "rar" | "7z" => ("ZIP", "Архив"),
        _ => ("FILE", "Файл"),
    }
}

fn is_image(name: &str) -> bool {
    attachment_kind(name).0 == "IMG"
}

fn safe_file_name(original: &str) -> String {
    let cleaned: String = original
        .chars()
        .map(|ch| {
            if r#"<>:"/\|?*"#.contains(ch) {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.').to_string();
    let name = if trimmed.is_empty() {
        "file".to_string()
    } else {
        trimmed
    };
    name.chars().take(80).collect()
}

fn copy_attachment(id: u32, src: &Path) -> Result<Attachment, String> {
    let dir = attachments_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let display = src
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    if display.is_empty() {
        return Err("У выбранного файла нет имени".to_string());
    }
    let safe = safe_file_name(&display);
    let mut file = format!("{id}-{safe}");
    let mut n = 2;
    while dir.join(&file).exists() {
        file = format!("{id}-{n}-{safe}");
        n += 1;
    }
    std::fs::copy(src, dir.join(&file)).map_err(|e| e.to_string())?;
    Ok(Attachment {
        name: display,
        file,
    })
}

fn open_file(path: &Path) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", ""])
            .arg(path)
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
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
    v.selection.stroke = Stroke::new(1.0_f32, text_color());

    let r = CornerRadius::same(6);
    v.widgets.noninteractive.corner_radius = r;
    v.widgets.inactive.corner_radius = r;
    v.widgets.hovered.corner_radius = r;
    v.widgets.active.corner_radius = r;
    v.widgets.inactive.bg_fill = Color32::from_rgb(58, 58, 68);
    v.widgets.hovered.bg_fill = Color32::from_rgb(88, 88, 100);
    v.widgets.active.bg_fill = Color32::from_rgb(112, 112, 126);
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

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let lerp = |x: u8, y: u8| ((x as f32) + ((y as f32) - (x as f32)) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        lerp(a.r(), b.r()),
        lerp(a.g(), b.g()),
        lerp(a.b(), b.b()),
        lerp(a.a(), b.a()),
    )
}

fn contrast_color(bg: Color32) -> Color32 {
    let luminance =
        0.299 * bg.r() as f32 + 0.587 * bg.g() as f32 + 0.114 * bg.b() as f32;
    if luminance > 150.0 {
        Color32::from_rgb(10, 10, 12)
    } else {
        Color32::WHITE
    }
}

fn paint_gradient_round_rect(
    p: &egui::Painter,
    rect: Rect,
    radius: f32,
    from: Color32,
    to: Color32,
) {
    if from == to || rect.width() <= 1.0 {
        p.rect_filled(
            rect,
            CornerRadius::same(radius.round().clamp(0.0, 255.0) as u8),
            from,
        );
        return;
    }
    let r = radius.min(rect.height() * 0.5).max(0.0);
    let steps = (rect.width().ceil() as usize).clamp(16, 120);
    let w = rect.width() / steps as f32;
    for i in 0..steps {
        let x0 = rect.left() + i as f32 * w;
        let x1 = x0 + w + 0.5;
        let cx = (x0 + x1) * 0.5;
        let dx = if cx < rect.left() + r {
            rect.left() + r - cx
        } else if cx > rect.right() - r {
            cx - (rect.right() - r)
        } else {
            0.0
        };
        let inset = if dx > 0.0 {
            r - (r * r - dx * dx).max(0.0).sqrt()
        } else {
            0.0
        };
        let slice = Rect::from_min_max(
            pos2(x0, rect.top() + inset),
            pos2(x1, rect.bottom() - inset),
        );
        let t = (cx - rect.left()) / rect.width();
        p.rect_filled(
            slice,
            CornerRadius::same(0),
            lerp_color(from, to, t),
        );
    }
}

fn bg_gradient_active(settings: &Settings) -> bool {
    settings.bg_gradient && !settings.minimal
}

fn paint_background(ctx: &egui::Context, settings: &Settings) {
    if !bg_gradient_active(settings) {
        return;
    }
    let rect = ctx.screen_rect();
    let time = ctx.input(|i| i.time);
    let wave = (0.5 + 0.5 * (time * 0.16).sin() as f32) * 0.16;
    let from = rgb(settings.bg_from);
    let to = rgb(settings.bg_to);
    let a = lerp_color(from, to, wave);
    let b = lerp_color(to, from, wave * 0.6);
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), a);
    mesh.colored_vertex(rect.right_top(), lerp_color(a, b, 0.35));
    mesh.colored_vertex(rect.right_bottom(), b);
    mesh.colored_vertex(rect.left_bottom(), lerp_color(a, b, 0.65));
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ctx.layer_painter(egui::LayerId::background())
        .add(egui::Shape::mesh(mesh));
}

fn paint_gradient_word(
    p: &egui::Painter,
    center: Pos2,
    text: &str,
    size: f32,
    tracking: f32,
    from: Color32,
    to: Color32,
    phase: f32,
) {
    let font = FontId::proportional(size);
    let galleys: Vec<_> = text
        .chars()
        .map(|ch| p.layout_no_wrap(ch.to_string(), font.clone(), text_color()))
        .collect();
    let total: f32 = galleys.iter().map(|g| g.size().x).sum::<f32>()
        + tracking * (galleys.len().saturating_sub(1)) as f32;
    let start_x = center.x - total / 2.0;
    let mut x = start_x;
    for g in galleys {
        let w = g.size().x;
        let h = g.size().y;
        let t = ((x - start_x) / total.max(1.0) + phase).rem_euclid(1.0);
        let wave = 0.5 - 0.5 * (t * std::f32::consts::TAU).cos();
        let color = lerp_color(from, to, wave);
        p.galley_with_override_text_color(pos2(x, center.y - h / 2.0), g, color);
        x += w + tracking;
    }
}

fn paint_theme_text(
    p: &egui::Painter,
    pos: Pos2,
    align: Align2,
    text: &str,
    font: FontId,
    base: Color32,
) {
    if !text_gradient() || text.is_empty() {
        p.text(pos, align, text, font, base);
        return;
    }
    let galleys: Vec<_> = text
        .chars()
        .map(|ch| p.layout_no_wrap(ch.to_string(), font.clone(), base))
        .collect();
    let total: f32 = galleys.iter().map(|g| g.size().x).sum();
    let max_h = galleys
        .iter()
        .map(|g| g.size().y)
        .fold(0.0_f32, f32::max);
    let start_x = match align.x() {
        egui::Align::Min => pos.x,
        egui::Align::Center => pos.x - total / 2.0,
        egui::Align::Max => pos.x - total,
    };
    let start_y = match align.y() {
        egui::Align::Min => pos.y,
        egui::Align::Center => pos.y - max_h / 2.0,
        egui::Align::Max => pos.y - max_h,
    };
    let mut x = start_x;
    for g in galleys {
        let w = g.size().x;
        let h = g.size().y;
        let t = if total > 0.0 {
            (x - start_x) / total
        } else {
            0.0
        };
        let color = lerp_color(text_from(), text_to(), t);
        p.galley_with_override_text_color(
            pos2(x, start_y + (max_h - h) / 2.0),
            g,
            color,
        );
        x += w;
    }
}

fn scale_dialog_ui(ui: &mut egui::Ui, k: f32) {
    if (k - 1.0).abs() < 0.001 {
        return;
    }
    let style = ui.style_mut();
    for font in style.text_styles.values_mut() {
        font.size *= k;
    }
    style.spacing.item_spacing *= k;
    style.spacing.button_padding *= k;
    style.spacing.interact_size *= k;
}

fn dialog_header(ui: &mut egui::Ui, caption: &str, title: &str, k: f32) -> bool {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 50.0 * k), Sense::hover());
    let p = ui.painter().clone();
    p.text(
        pos2(rect.left(), rect.top() + 4.0 * k),
        Align2::LEFT_TOP,
        caption,
        FontId::proportional(9.5 * k),
        faint_color(),
    );
    let text_painter = p.with_clip_rect(Rect::from_min_max(
        pos2(rect.left(), rect.top()),
        pos2(rect.right() - 40.0 * k, rect.bottom()),
    ));
    paint_theme_text(
        &text_painter,
        pos2(rect.left(), rect.top() + 19.0 * k),
        Align2::LEFT_TOP,
        title,
        FontId::proportional(20.0 * k),
        text_color(),
    );

    let btn = Rect::from_center_size(
        pos2(rect.right() - 12.0 * k, rect.top() + 14.0 * k),
        Vec2::splat(28.0 * k),
    );
    let close_id = ui.id().with(("dialog_close", caption));
    let resp = ui.interact(btn, close_id, Sense::click());
    let t = ui
        .ctx()
        .animate_bool_with_time(close_id, resp.hovered(), 0.13);
    p.rect_filled(
        btn,
        CornerRadius::same((8.0 * k) as u8),
        lerp_color(Color32::TRANSPARENT, CARD_HOVER, t),
    );
    let c = btn.center();
    let col = lerp_color(muted_color(), text_color(), t);
    p.line_segment(
        [c + vec2(-4.0 * k, -4.0 * k), c + vec2(4.0 * k, 4.0 * k)],
        Stroke::new(1.3_f32, col),
    );
    p.line_segment(
        [c + vec2(4.0 * k, -4.0 * k), c + vec2(-4.0 * k, 4.0 * k)],
        Stroke::new(1.3_f32, col),
    );
    ui.add_space(12.0 * k);
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

fn dialog(
    ctx: &egui::Context,
    id: &str,
    width: f32,
    k: f32,
    anim: f32,
    add: impl FnOnce(&mut egui::Ui),
) {
    egui::Window::new(id)
        .id(Id::new(("lumora_dialog", id)))
        .title_bar(false)
        .resizable(false)
        .collapsible(false)
        .anchor(
            Align2::CENTER_CENTER,
            vec2(0.0, (1.0 - anim) * 12.0),
        )
        .min_width(width * k)
        .max_width(width * k)
        .frame(
            Frame::new()
                .fill(PANEL)
                .corner_radius(CornerRadius::same((16.0 * k) as u8))
                .inner_margin(Margin::same((22.0 * k) as i8))
                .stroke(Stroke::new(1.0_f32, BORDER)),
        )
        .show(ctx, |ui| {
            scale_dialog_ui(ui, k);
            add(ui);
        });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BtnKind {
    Primary,
    Ghost,
    Danger,
}

fn text_width(ui: &egui::Ui, text: &str, size: f32) -> f32 {
    ui.painter()
        .layout_no_wrap(text.to_string(), FontId::proportional(size), text_color())
        .size()
        .x
}

fn button(ui: &mut egui::Ui, text: &str, kind: BtnKind, k: f32) -> egui::Response {
    let font = FontId::proportional(13.0 * k);
    let w = (text_width(ui, text, 13.0 * k) + 34.0 * k).max(74.0 * k);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 36.0 * k), Sense::click());
    let t = ui
        .ctx()
        .animate_bool_with_time(resp.id, resp.hovered(), 0.13);
    let p = ui.painter();
    let radius = 9.0 * k;
    let col = match kind {
        BtnKind::Primary => {
            let from = lerp_color(button_from(), Color32::WHITE, t * 0.18);
            let to = lerp_color(button_to(), Color32::WHITE, t * 0.18);
            if button_gradient() {
                paint_gradient_round_rect(p, rect, radius, from, to);
                contrast_color(lerp_color(from, to, 0.5))
            } else {
                p.rect_filled(
                    rect,
                    CornerRadius::same(radius as u8),
                    from,
                );
                contrast_color(from)
            }
        }
        BtnKind::Ghost => {
            p.rect_filled(
                rect,
                CornerRadius::same(radius as u8),
                lerp_color(BORDER, button_color(), t),
            );
            p.rect_filled(
                rect.shrink(1.0 * k),
                CornerRadius::same((radius - 1.0) as u8),
                lerp_color(PANEL, CARD_HOVER, t),
            );
            lerp_color(muted_color(), button_color(), t)
        }
        BtnKind::Danger => {
            p.rect_filled(
                rect,
                CornerRadius::same(radius as u8),
                lerp_color(BORDER, BORDER_HOVER, t),
            );
            p.rect_filled(
                rect.shrink(1.0 * k),
                CornerRadius::same((radius - 1.0) as u8),
                lerp_color(PANEL, Color32::from_rgb(42, 22, 24), t),
            );
            DANGER
        }
    };
    p.text(rect.center(), Align2::CENTER_CENTER, text, font, col);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn chip(ui: &mut egui::Ui, text: &str, selected: bool, k: f32) -> egui::Response {
    let w = text_width(ui, text, 11.0 * k) + 24.0 * k;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 27.0 * k), Sense::click());
    let hover_t = ui
        .ctx()
        .animate_bool_with_time(resp.id, resp.hovered(), 0.13);
    let select_t = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("selected"), selected, 0.18);
    let base = lerp_color(FIELD, CARD_HOVER, hover_t);
    let from = lerp_color(base, button_from(), select_t);
    let to = lerp_color(base, button_to(), select_t);
    let p = ui.painter();
    if select_t > 0.001 {
        paint_gradient_round_rect(p, rect, 14.0 * k, from, to);
    } else {
        p.rect_filled(rect, CornerRadius::same((14.0 * k) as u8), base);
    }
    let col = lerp_color(
        lerp_color(muted_color(), text_color(), hover_t),
        contrast_color(button_color()),
        select_t,
    );
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(11.0 * k),
        col,
    );
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn caption(ui: &mut egui::Ui, text: &str, k: f32) {
    ui.label(RichText::new(text).size(9.5 * k).color(faint_color()));
}

fn check_row(ui: &mut egui::Ui, checked: &mut bool, text: &str, k: f32) -> egui::Response {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 26.0 * k), Sense::click());
    let hover_t = ui
        .ctx()
        .animate_bool_with_time(resp.id, resp.hovered(), 0.13);
    let check_t = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("checked"), *checked, 0.14);
    let p = ui.painter();
    let box_rect = Rect::from_center_size(
        pos2(rect.left() + 8.0 * k, rect.center().y),
        Vec2::splat(15.0 * k),
    );
    p.rect_filled(
        box_rect,
        CornerRadius::same((4.0 * k) as u8),
        lerp_color(BORDER, BORDER_HOVER, hover_t),
    );
    p.rect_filled(
        box_rect.shrink(1.0 * k),
        CornerRadius::same((3.0 * k) as u8),
        lerp_color(FIELD, button_color(), check_t),
    );
    let c = box_rect.center();
    let check_base = contrast_color(button_color());
    let check_col = Color32::from_rgba_unmultiplied(
        check_base.r(),
        check_base.g(),
        check_base.b(),
        (check_t * 255.0).round() as u8,
    );
    p.line_segment(
        [
            pos2(c.x - 3.0 * k, c.y),
            pos2(c.x - 0.8 * k, c.y + 2.4 * k),
        ],
        Stroke::new(1.5_f32, check_col),
    );
    p.line_segment(
        [
            pos2(c.x - 0.8 * k, c.y + 2.4 * k),
            pos2(c.x + 3.6 * k, c.y - 2.6 * k),
        ],
        Stroke::new(1.5_f32, check_col),
    );
    p.text(
        pos2(rect.left() + 25.0 * k, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(12.0 * k),
        lerp_color(muted_color(), text_color(), hover_t),
    );
    if resp.clicked() {
        *checked = !*checked;
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn note_box(ui: &mut egui::Ui, text: &str, k: f32) {
    Frame::new()
        .fill(CARD)
        .corner_radius(CornerRadius::same((10.0 * k) as u8))
        .inner_margin(Margin::symmetric((14.0 * k) as i8, (12.0 * k) as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(text).size(13.0 * k).color(muted_color()));
        });
}

// ───────────────────────── Приложение ─────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
enum Overlay {
    None,
    Categories,
    CategoryView,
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
    d_category: Option<u32>,
    d_back: Overlay,
    new_category: String,
    category_error: String,
    adding_category: bool,
    focus_new_category: bool,
    view_category: Option<u32>,
    data_view_back: Overlay,
    deleting_category: Option<u32>,

    r_title: String,
    r_note: String,
    r_when: String,
    r_error: String,

    revealed: HashSet<u32>,
    copied: bool,
    autostart: bool,
    settings: Settings,
    settings_msg: String,
    theme_text_applied: Color32,
    preview_cache: HashMap<String, Option<egui::TextureHandle>>,
    dialog_start: f64,
    dialog_anim: f32,
    prev_overlay: Overlay,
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
            d_category: None,
            d_back: Overlay::None,
            new_category: String::new(),
            category_error: String::new(),
            adding_category: false,
            focus_new_category: false,
            view_category: None,
            data_view_back: Overlay::None,
            deleting_category: None,

            r_title: String::new(),
            r_note: String::new(),
            r_when: default_when(),
            r_error: String::new(),

            revealed: HashSet::new(),
            copied: false,
            autostart: autostart_enabled(),
            settings: load_settings(),
            settings_msg: String::new(),
            theme_text_applied: TEXT_DEFAULT,
            preview_cache: HashMap::new(),
            dialog_start: 0.0,
            dialog_anim: 1.0,
            prev_overlay: Overlay::None,
        }
    }

    fn ensure_preview(
        &mut self,
        ctx: &egui::Context,
        file: &str,
    ) -> Option<(egui::TextureId, Vec2)> {
        if !self.preview_cache.contains_key(file) {
            let loaded = (|| {
                let path = attachments_dir().join(file);
                let img = image::open(&path).ok()?.to_rgba8();
                let thumb = image::imageops::thumbnail(&img, 360, 240);
                let size = [thumb.width() as usize, thumb.height() as usize];
                let color = egui::ColorImage::from_rgba_unmultiplied(size, thumb.as_raw());
                Some(ctx.load_texture(
                    format!("lumora-preview-{file}"),
                    color,
                    egui::TextureOptions::LINEAR,
                ))
            })();
            self.preview_cache.insert(file.to_string(), loaded);
        }
        self.preview_cache
            .get(file)
            .and_then(|tex| tex.as_ref())
            .map(|tex| (tex.id(), tex.size_vec2()))
    }

    fn save_settings(&self) {
        if let Ok(text) = serde_json::to_string_pretty(&self.settings) {
            if let Some(dir) = settings_path().parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(settings_path(), text);
        }
    }

    fn attach_file(&mut self, id: u32, src: &Path) {
        match copy_attachment(id, src) {
            Ok(attachment) => {
                let mut g = lock(&self.shared);
                if let Some(entry) = g.store.entries.iter_mut().find(|e| e.id == id) {
                    entry.attachments.push(attachment);
                    save(&mut g);
                } else {
                    let _ = std::fs::remove_file(attachments_dir().join(&attachment.file));
                }
            }
            Err(err) => {
                lock(&self.shared).error = Some(format!("Не удалось прикрепить файл: {err}"));
            }
        }
    }

    fn remove_attachment(&mut self, id: u32, file: &str) {
        {
            let mut g = lock(&self.shared);
            if let Some(entry) = g.store.entries.iter_mut().find(|e| e.id == id) {
                entry.attachments.retain(|a| a.file != file);
                save(&mut g);
            }
        }
        let _ = std::fs::remove_file(attachments_dir().join(file));
        self.preview_cache.remove(file);
    }

    // ── шапка ──

    fn header(&mut self, ctx: &egui::Context) {
        let mut minimize = false;
        let mut maximize = false;
        let mut close = false;

        egui::TopBottomPanel::top("header")
            .exact_height(124.0)
            .frame(
                Frame::new()
                    .fill(if bg_gradient_active(&self.settings) {
                        Color32::TRANSPARENT
                    } else {
                        BG
                    })
                    .inner_margin(Margin::symmetric(40, 0)),
            )
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                let p = ui.painter().clone();
                let phase = ctx.input(|i| i.time) as f32 * 0.11;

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

                let (title_from, title_to) = if self.settings.minimal {
                    (text_color(), text_color())
                } else {
                    (rgb(self.settings.title_from), rgb(self.settings.title_to))
                };
                paint_gradient_word(
                    &p,
                    pos2(rect.center().x, rect.top() + 57.0),
                    APP_NAME,
                    38.5,
                    8.5,
                    title_from,
                    title_to,
                    phase,
                );

                if !self.settings.minimal {
                    p.text(
                        pos2(rect.left(), rect.top() + 57.0),
                        Align2::LEFT_CENTER,
                        format!("v{APP_VERSION}"),
                        FontId::proportional(10.0),
                        faint_color(),
                    );
                }

                let btn = Rect::from_center_size(
                    pos2(rect.right() - 160.0, rect.top() + 57.0),
                    vec2(96.0, 30.0),
                );
                let resp = ui.interact(btn, Id::new("open_settings"), Sense::click());
                let t = ui.ctx().animate_bool_with_time(
                    Id::new("open_settings"),
                    resp.hovered(),
                    0.13,
                );
                if t > 0.001 {
                    p.rect_filled(
                        btn,
                        CornerRadius::same(15),
                        lerp_color(Color32::TRANSPARENT, CARD, t),
                    );
                }
                p.text(
                    btn.center(),
                    Align2::CENTER_CENTER,
                    "Настройки",
                    FontId::proportional(12.0),
                    lerp_color(muted_color(), text_color(), t),
                );
                if resp.clicked() {
                    self.settings_msg.clear();
                    self.overlay = Overlay::Settings;
                }
                resp.on_hover_cursor(CursorIcon::PointingHand);

                let y = rect.top() + 57.0;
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

    fn data_column(
        &mut self,
        ui: &mut egui::Ui,
        entries: &[Entry],
        categories: &[Category],
    ) {
        column_header(ui, "ДАННЫЕ", entries.len());
        if categories_button(ui, categories.len()).clicked() {
            self.overlay = Overlay::Categories;
        }
        ui.add_space(10.0);
        ui.label(
            RichText::new(if entries.is_empty() {
                "Создайте категорию и добавьте данные"
            } else {
                "Записи находятся внутри категорий"
            })
            .size(11.0)
            .color(faint_color()),
        );
    }

    fn reminder_column(&mut self, ui: &mut egui::Ui, reminders: &[Reminder]) {
        column_header(ui, "НАПОМИНАНИЯ", reminders.len());
        if add_tile(ui, "reminders").clicked() {
            self.start_reminder_form();
        }
        ui.add_space(10.0);

        let height = ui.available_height().max(80.0);
        ScrollArea::vertical()
            .id_salt("lumora_reminders_scroll")
            .auto_shrink([false, false])
            .max_height(height)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if reminders.is_empty() {
                    ui.label(RichText::new("Пока нет напоминаний").size(11.0).color(faint_color()));
                    ui.add_space(8.0);
                }
                for r in reminders {
                    if reminder_card(ui, r.id, r).clicked() {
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
                self.d_category = e.category_id;
            }
            None => {
                self.d_title.clear();
                self.d_value.clear();
                self.d_secret = false;
                self.d_edit = None;
                self.d_category = None;
            }
        }
        self.d_back = Overlay::None;
        self.d_error.clear();
        self.overlay = Overlay::DataForm;
    }

    fn start_data_form_in_category(&mut self, category_id: Option<u32>, back: Overlay) {
        self.start_data_form(None);
        self.d_category = category_id;
        self.d_back = back;
        self.overlay = Overlay::DataForm;
    }

    fn data_form_back(&mut self) {
        let back = self.d_back;
        self.d_back = Overlay::None;
        self.overlay = back;
    }

    fn open_category(&mut self, category_id: Option<u32>) {
        self.view_category = category_id;
        self.overlay = Overlay::CategoryView;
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
                    ui.label(RichText::new(err).size(12.5).color(text_color()));
                    ui.add_space(8.0);
                    if button(ui, "Закрыть", BtnKind::Ghost, 1.0).clicked() {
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
                            .color(muted_color()),
                    );
                    ui.add_space(4.0);
                    for a in alerts {
                        ui.label(RichText::new(a).size(14.0).color(text_color()));
                    }
                    ui.add_space(8.0);
                    if button(ui, "Понятно", BtnKind::Ghost, 1.0).clicked() {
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

    fn overlays(
        &mut self,
        ctx: &egui::Context,
        entries: &[Entry],
        reminders: &[Reminder],
        categories: &[Category],
    ) {
        match self.overlay {
            Overlay::None => {}
            Overlay::Categories => self.categories_dialog(ctx, entries, categories),
            Overlay::CategoryView => self.category_view_dialog(ctx, entries, categories),
            Overlay::DataForm => self.data_form(ctx, categories),
            Overlay::DataView => self.data_view(ctx, entries, categories),
            Overlay::ReminderForm => self.reminder_form(ctx),
            Overlay::ReminderView => self.reminder_view(ctx, reminders),
            Overlay::Settings => self.settings_dialog(ctx),
        }
    }

    fn categories_dialog(
        &mut self,
        ctx: &egui::Context,
        entries: &[Entry],
        categories: &[Category],
    ) {
        let mut close = false;
        let mut create = false;
        let k = self.settings.dialog_scale;
        let mut open_category: Option<u32> = None;
        let mut add_category: Option<u32> = None;
        let mut open_uncategorized = false;
        let mut add_uncategorized = false;
        let mut delete_now: Option<u32> = None;

        dialog(ctx, "categories", 480.0, k, self.dialog_anim, |ui| {
            if dialog_header(ui, "ДАННЫЕ", "Категории", k) {
                close = true;
            }

            ui.horizontal(|ui| {
                if add_tile(ui, "new_category").clicked() {
                    self.adding_category = true;
                    self.focus_new_category = true;
                    self.category_error.clear();
                }
                ui.vertical(|ui| {
                    ui.add_space(8.0 * k);
                    ui.label(RichText::new("Новая категория").size(14.0 * k).color(text_color()));
                    ui.add_space(2.0 * k);
                    ui.label(
                        RichText::new("Создать раздел для данных")
                            .size(10.5 * k)
                            .color(faint_color()),
                    );
                });
            });

            if self.adding_category {
                ui.add_space(10.0 * k);
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.new_category)
                        .desired_width(f32::INFINITY)
                        .hint_text("Название категории"),
                );
                if self.focus_new_category {
                    resp.request_focus();
                    self.focus_new_category = false;
                }
                if !self.category_error.is_empty() {
                    ui.add_space(4.0 * k);
                    ui.label(
                        RichText::new(self.category_error.as_str())
                            .size(11.0 * k)
                            .color(DANGER),
                    );
                }
                ui.add_space(6.0 * k);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if button(ui, "Создать", BtnKind::Primary, k).clicked() {
                            create = true;
                        }
                        ui.add_space(4.0 * k);
                        if button(ui, "Отмена", BtnKind::Ghost, k).clicked() {
                            self.adding_category = false;
                            self.new_category.clear();
                            self.category_error.clear();
                        }
                    });
                });
            }

            ui.add_space(16.0 * k);
            let uncategorized_count = entries
                .iter()
                .filter(|e| {
                    e.category_id
                        .map_or(true, |id| !categories.iter().any(|c| c.id == id))
                })
                .count();
            if categories.is_empty() && uncategorized_count == 0 {
                ui.label(
                    RichText::new("Пока нет категорий. Нажмите «+», чтобы создать первую.")
                        .size(11.0 * k)
                        .color(faint_color()),
                );
            } else {
                let max_h = ui.ctx().screen_rect().height() * 0.42;
                ScrollArea::vertical()
                    .id_salt("lumora_categories_scroll")
                    .max_height(max_h)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        for category in categories {
                            let count = entries
                                .iter()
                                .filter(|e| e.category_id == Some(category.id))
                                .count();
                            if self.deleting_category == Some(category.id) {
                                Frame::new()
                                    .fill(CARD)
                                    .corner_radius(CornerRadius::same(
                                        (10.0 * k) as u8,
                                    ))
                                    .inner_margin(Margin::symmetric(
                                        (14.0 * k) as i8,
                                        (12.0 * k) as i8,
                                    ))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.label(
                                            RichText::new(format!(
                                                "Удалить категорию «{}»?",
                                                category.name
                                            ))
                                            .size(12.5 * k)
                                            .color(text_color()),
                                        );
                                        ui.add_space(2.0 * k);
                                        ui.label(
                                            RichText::new(
                                                "Записи останутся в «Без категории».",
                                            )
                                            .size(10.5 * k)
                                            .color(muted_color()),
                                        );
                                        ui.add_space(6.0 * k);
                                        ui.horizontal(|ui| {
                                            if button(
                                                ui,
                                                "Удалить",
                                                BtnKind::Danger,
                                                k,
                                            )
                                            .clicked()
                                            {
                                                delete_now = Some(category.id);
                                            }
                                            if button(
                                                ui,
                                                "Отмена",
                                                BtnKind::Ghost,
                                                k,
                                            )
                                            .clicked()
                                            {
                                                self.deleting_category = None;
                                            }
                                        });
                                    });
                                ui.add_space(8.0 * k);
                                continue;
                            }
                            let (open, add, remove) =
                                category_row(ui, Some(category), count, k, true);
                            if open {
                                open_category = Some(category.id);
                            }
                            if add {
                                add_category = Some(category.id);
                            }
                            if remove {
                                self.deleting_category = Some(category.id);
                            }
                            ui.add_space(8.0 * k);
                        }
                        if uncategorized_count > 0 {
                            let (open, add, _) =
                                category_row(ui, None, uncategorized_count, k, false);
                            if open {
                                open_uncategorized = true;
                            }
                            if add {
                                add_uncategorized = true;
                            }
                            ui.add_space(8.0 * k);
                        }
                    });
            }
        });

        if let Some(id) = open_category {
            self.open_category(Some(id));
        }
        if open_uncategorized {
            self.open_category(None);
        }
        if let Some(id) = add_category {
            self.start_data_form_in_category(Some(id), Overlay::Categories);
        }
        if add_uncategorized {
            self.start_data_form_in_category(None, Overlay::Categories);
        }
        if let Some(id) = delete_now {
            let mut g = lock(&self.shared);
            g.store.categories.retain(|c| c.id != id);
            for entry in g.store.entries.iter_mut() {
                if entry.category_id == Some(id) {
                    entry.category_id = None;
                }
            }
            save(&mut g);
            drop(g);
            self.deleting_category = None;
            if self.view_category == Some(id) {
                self.view_category = None;
            }
        }

        if create {
            let name = self.new_category.trim().to_string();
            if name.is_empty() {
                self.category_error = "Введите название".to_string();
            } else if name.chars().count() > 32 {
                self.category_error = "Название длиннее 32 символов".to_string();
            } else if categories
                .iter()
                .any(|c| c.name.to_lowercase() == name.to_lowercase())
            {
                self.category_error = "Такая категория уже есть".to_string();
            } else {
                let mut g = lock(&self.shared);
                g.store.next_id += 1;
                let id = g.store.next_id;
                g.store.categories.push(Category { id, name });
                save(&mut g);
                drop(g);
                self.new_category.clear();
                self.category_error.clear();
                self.adding_category = false;
            }
        }
        if close {
            self.overlay = Overlay::None;
        }
    }

    fn category_view_dialog(
        &mut self,
        ctx: &egui::Context,
        entries: &[Entry],
        categories: &[Category],
    ) {
        let category = self
            .view_category
            .and_then(|id| categories.iter().find(|c| c.id == id).cloned());
        if self.view_category.is_some() && category.is_none() {
            self.overlay = Overlay::Categories;
            return;
        }
        let name = category
            .as_ref()
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "Без категории".to_string());
        let k = self.settings.dialog_scale;
        let mut close = false;
        let mut add = false;
        let mut open_entry: Option<u32> = None;

        dialog(ctx, "category_view", 460.0, k, self.dialog_anim, |ui| {
            if dialog_header(ui, "КАТЕГОРИЯ", &name, k) {
                close = true;
            }
            let list: Vec<&Entry> = entries
                .iter()
                .filter(|e| e.category_id == self.view_category)
                .collect();

            ui.horizontal(|ui| {
                if add_tile(ui, "category_view_add").clicked() {
                    add = true;
                }
                ui.vertical(|ui| {
                    ui.add_space(8.0 * k);
                    ui.label(RichText::new("Добавить данные").size(14.0 * k).color(text_color()));
                    ui.add_space(2.0 * k);
                    ui.label(
                        RichText::new(entries_label(list.len()))
                            .size(10.5 * k)
                            .color(faint_color()),
                    );
                });
            });

            ui.add_space(14.0 * k);
            if list.is_empty() {
                ui.label(
                    RichText::new("В этой категории пока нет записей.")
                        .size(11.0 * k)
                        .color(faint_color()),
                );
            } else {
                let max_h = ui.ctx().screen_rect().height() * 0.46;
                ScrollArea::vertical()
                    .id_salt("lumora_category_entries")
                    .max_height(max_h)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        for entry in &list {
                            if data_card(ui, entry.id, &entry.title).clicked() {
                                open_entry = Some(entry.id);
                            }
                            ui.add_space(8.0 * k);
                        }
                    });
            }

            ui.add_space(14.0 * k);
            if button(ui, "Назад", BtnKind::Ghost, k).clicked() {
                close = true;
            }
        });

        if add {
            self.start_data_form_in_category(self.view_category, Overlay::CategoryView);
        }
        if let Some(id) = open_entry {
            self.overlay_id = id;
            self.data_view_back = Overlay::CategoryView;
            self.overlay = Overlay::DataView;
            self.copied = false;
        }
        if close {
            self.overlay = Overlay::Categories;
        }
    }

    fn data_form(&mut self, ctx: &egui::Context, categories: &[Category]) {
        let editing = self.d_edit.is_some();
        let mut close = false;
        let mut submit = false;
        let k = self.settings.dialog_scale;

        dialog(ctx, "data_form", 440.0, k, self.dialog_anim, |ui| {
            if dialog_header(
                ui,
                "ДАННЫЕ",
                if editing {
                    "Изменить запись"
                } else {
                    "Новая запись"
                },
                k,
            ) {
                close = true;
            }

            ui.label(RichText::new("Категория").size(11.0 * k).color(muted_color()));
            ui.add_space(3.0 * k);
            ui.horizontal_wrapped(|ui| {
                if chip(ui, "Без категории", self.d_category.is_none(), k).clicked() {
                    self.d_category = None;
                }
                for category in categories {
                    if chip(
                        ui,
                        &category.name,
                        self.d_category == Some(category.id),
                        k,
                    )
                    .clicked()
                    {
                        self.d_category = Some(category.id);
                    }
                }
            });
            if categories.is_empty() {
                ui.add_space(4.0 * k);
                ui.label(
                    RichText::new("Категории создаются в разделе «Категории».")
                        .size(10.0 * k)
                        .color(faint_color()),
                );
            }
            ui.add_space(10.0 * k);

            ui.label(RichText::new("Название").size(11.0 * k).color(muted_color()));
            ui.add_space(3.0 * k);
            ui.add(
                egui::TextEdit::singleline(&mut self.d_title)
                    .desired_width(f32::INFINITY)
                    .hint_text("Например: Паспорт"),
            );
            ui.add_space(10.0 * k);

            ui.label(RichText::new("Значение").size(11.0 * k).color(muted_color()));
            ui.add_space(3.0 * k);
            ui.add(
                egui::TextEdit::multiline(&mut self.d_value)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY)
                    .hint_text("Текст, номер или пароль"),
            );
            ui.add_space(10.0 * k);

            check_row(ui, &mut self.d_secret, "Скрывать значение", k);
            ui.add_space(4.0 * k);
            ui.label(
                RichText::new("Файлы можно прикрепить после сохранения.")
                    .size(10.0 * k)
                    .color(faint_color()),
            );

            if !self.d_error.is_empty() {
                ui.add_space(6.0 * k);
                ui.label(
                    RichText::new(self.d_error.as_str())
                        .size(12.0 * k)
                        .color(DANGER),
                );
            }

            ui.add_space(16.0 * k);
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if button(
                        ui,
                        if editing { "Сохранить" } else { "Добавить" },
                        BtnKind::Primary,
                        k,
                    )
                    .clicked()
                    {
                        submit = true;
                    }
                    ui.add_space(4.0 * k);
                    if button(ui, "Отмена", BtnKind::Ghost, k).clicked() {
                        close = true;
                    }
                });
            });
        });

        if close {
            self.data_form_back();
        }
        if submit {
            let title = self.d_title.trim().to_string();
            if title.is_empty() {
                self.d_error = "Введите название".to_string();
            } else {
                let value = self.d_value.clone();
                let secret = self.d_secret;
                let edit = self.d_edit;
                let category_id = self.d_category;
                let mut g = lock(&self.shared);
                if let Some(id) = edit {
                    if let Some(e) = g.store.entries.iter_mut().find(|e| e.id == id) {
                        e.title = title;
                        e.value = value;
                        e.secret = secret;
                        e.category_id = category_id;
                    }
                } else {
                    g.store.next_id += 1;
                    let id = g.store.next_id;
                    g.store.entries.push(Entry {
                        id,
                        title,
                        value,
                        secret,
                        attachments: Vec::new(),
                        category_id,
                    });
                }
                save(&mut g);
                drop(g);
                self.data_form_back();
                self.d_error.clear();
            }
        }
    }

    fn data_view(
        &mut self,
        ctx: &egui::Context,
        entries: &[Entry],
        categories: &[Category],
    ) {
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
        let k = self.settings.dialog_scale;
        let category_name = entry
            .category_id
            .and_then(|id| categories.iter().find(|c| c.id == id))
            .map(|c| c.name.clone());
        let header_caption = if let Some(name) = category_name {
            format!("ДАННЫЕ · {}", name.to_uppercase())
        } else {
            "ДАННЫЕ".to_string()
        };

        let mut close = false;
        let mut edit = false;
        let mut delete = false;
        let mut delete_file: Option<String> = None;

        dialog(ctx, "data_view", 460.0, k, self.dialog_anim, |ui| {
            if dialog_header(ui, &header_caption, &entry.title, k) {
                close = true;
            }

            Frame::new()
                .fill(CARD)
                .corner_radius(CornerRadius::same((10.0 * k) as u8))
                .inner_margin(Margin::same((14.0 * k) as i8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        egui::Label::new(
                            RichText::new(shown_value.as_str())
                                .size(13.5 * k)
                                .color(text_color()),
                        )
                        .selectable(true),
                    );
                });

            if entry.secret {
                ui.add_space(8.0 * k);
                if button(
                    ui,
                    if hidden { "Показать" } else { "Скрыть" },
                    BtnKind::Ghost,
                    k,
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

            let images: Vec<Attachment> = entry
                .attachments
                .iter()
                .filter(|a| is_image(&a.name))
                .cloned()
                .collect();
            if !images.is_empty() {
                ui.add_space(14.0 * k);
                caption(ui, "ФОТО", k);
                ui.add_space(4.0 * k);
                ScrollArea::horizontal()
                    .id_salt("lumora_photo_previews")
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for a in &images {
                                if let Some((tex_id, size)) =
                                    self.ensure_preview(ui.ctx(), &a.file)
                                {
                                    let max = vec2(220.0 * k, 150.0 * k);
                                    let scale = (max.x / size.x)
                                        .min(max.y / size.y)
                                        .min(1.0);
                                    let draw = size * scale;
                                    Frame::new()
                                        .fill(CARD)
                                        .corner_radius(CornerRadius::same(
                                            (10.0 * k) as u8,
                                        ))
                                        .inner_margin(Margin::same((6.0 * k) as i8))
                                        .show(ui, |ui| {
                                            let resp = ui.add(
                                                egui::Image::new(
                                                    egui::load::SizedTexture::new(
                                                        tex_id, draw,
                                                    ),
                                                )
                                                .sense(Sense::click()),
                                            );
                                            if resp.clicked() {
                                                open_file(
                                                    &attachments_dir().join(&a.file),
                                                );
                                            }
                                        });
                                    ui.add_space(8.0 * k);
                                }
                            }
                        });
                    });
            }

            ui.add_space(14.0 * k);
            caption(ui, "ФАЙЛЫ", k);
            ui.add_space(4.0 * k);
            if button(ui, "Прикрепить файл", BtnKind::Ghost, k).clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Прикрепить файл")
                    .pick_file()
                {
                    self.attach_file(id, &path);
                }
            }

            if !entry.attachments.is_empty() {
                ui.add_space(6.0 * k);
                ScrollArea::vertical()
                    .id_salt("lumora_attachments")
                    .max_height(170.0 * k)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        for a in &entry.attachments {
                            let (open, remove) = attachment_row(ui, a, k);
                            if open {
                                open_file(&attachments_dir().join(&a.file));
                            }
                            if remove {
                                delete_file = Some(a.file.clone());
                            }
                            ui.add_space(6.0 * k);
                        }
                    });
            }

            ui.add_space(14.0 * k);
            ui.horizontal(|ui| {
                if button(ui, "Удалить", BtnKind::Danger, k).clicked() {
                    delete = true;
                }
                if button(ui, "Изменить", BtnKind::Ghost, k).clicked() {
                    edit = true;
                }
                if button(ui, "Копировать", BtnKind::Primary, k).clicked() {
                    ui.ctx().copy_text(entry.value.clone());
                    self.copied = true;
                }
                if self.copied {
                    ui.label(RichText::new("Скопировано").size(11.0 * k).color(faint_color()));
                }
            });
        });

        if let Some(file) = delete_file {
            self.remove_attachment(id, &file);
        }
        let back = self.data_view_back;
        if edit {
            self.start_data_form(Some(id));
            self.d_back = Overlay::DataView;
        }
        if delete {
            let files: Vec<String> = entry.attachments.iter().map(|a| a.file.clone()).collect();
            {
                let mut g = lock(&self.shared);
                g.store.entries.retain(|e| e.id != id);
                save(&mut g);
            }
            for file in files {
                let _ = std::fs::remove_file(attachments_dir().join(&file));
                self.preview_cache.remove(&file);
            }
            self.revealed.remove(&id);
            self.data_view_back = Overlay::None;
            self.overlay = back;
        }
        if close {
            self.data_view_back = Overlay::None;
            self.overlay = back;
        }
    }

    fn reminder_form(&mut self, ctx: &egui::Context) {
        let mut close = false;
        let mut create = false;
        let k = self.settings.dialog_scale;

        dialog(ctx, "reminder_form", 440.0, k, self.dialog_anim, |ui| {
            if dialog_header(ui, "НАПОМИНАНИЕ", "Новое напоминание", k) {
                close = true;
            }

            ui.label(RichText::new("О чём напомнить").size(11.0 * k).color(muted_color()));
            ui.add_space(3.0 * k);
            ui.add(
                egui::TextEdit::singleline(&mut self.r_title)
                    .desired_width(f32::INFINITY)
                    .hint_text("Название напоминания"),
            );
            ui.add_space(10.0 * k);

            ui.label(RichText::new("Когда").size(11.0 * k).color(muted_color()));
            ui.add_space(3.0 * k);
            ui.add(
                egui::TextEdit::singleline(&mut self.r_when)
                    .desired_width(f32::INFINITY)
                    .hint_text("2026-12-31 18:30 или +30m"),
            );
            ui.add_space(6.0 * k);
            ui.horizontal_wrapped(|ui| {
                if chip(ui, "+10 мин", false, k).clicked() {
                    self.r_when = (Local::now() + ChronoDuration::minutes(10))
                        .format(DATE_FMT)
                        .to_string();
                }
                if chip(ui, "+1 час", false, k).clicked() {
                    self.r_when = (Local::now() + ChronoDuration::hours(1))
                        .format(DATE_FMT)
                        .to_string();
                }
                if chip(ui, "+1 день", false, k).clicked() {
                    self.r_when = (Local::now() + ChronoDuration::days(1))
                        .format(DATE_FMT)
                        .to_string();
                }
                if chip(ui, "Завтра 09:00", false, k).clicked() {
                    self.r_when = (Local::now() + ChronoDuration::days(1))
                        .format("%Y-%m-%d 09:00")
                        .to_string();
                }
            });
            ui.add_space(4.0 * k);
            ui.label(
                RichText::new("Можно ввести дату вручную или таймер: +30m, +2h, +3d.")
                    .size(10.5 * k)
                    .color(faint_color()),
            );
            ui.add_space(10.0 * k);

            ui.label(RichText::new("Пояснение").size(11.0 * k).color(muted_color()));
            ui.add_space(3.0 * k);
            ui.add(
                egui::TextEdit::multiline(&mut self.r_note)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .hint_text("Необязательно"),
            );

            if !self.r_error.is_empty() {
                ui.add_space(6.0 * k);
                ui.label(
                    RichText::new(self.r_error.as_str())
                        .size(12.0 * k)
                        .color(DANGER),
                );
            }

            ui.add_space(16.0 * k);
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if button(ui, "Создать", BtnKind::Primary, k).clicked() {
                        create = true;
                    }
                    ui.add_space(4.0 * k);
                    if button(ui, "Отмена", BtnKind::Ghost, k).clicked() {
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
        let k = self.settings.dialog_scale;

        dialog(ctx, "reminder_view", 450.0, k, self.dialog_anim, |ui| {
            if dialog_header(ui, "НАПОМИНАНИЕ", &r.title, k) {
                close = true;
            }

            Frame::new()
                .fill(CARD)
                .corner_radius(CornerRadius::same((10.0 * k) as u8))
                .inner_margin(Margin::symmetric((14.0 * k) as i8, (11.0 * k) as i8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(fmt_full(&r.when))
                            .size(14.0 * k)
                            .color(text_color()),
                    );
                    ui.add_space(2.0 * k);
                    ui.label(RichText::new(status.as_str()).size(11.0 * k).color(muted_color()));
                });

            if !r.note.trim().is_empty() {
                ui.add_space(8.0 * k);
                note_box(ui, r.note.trim(), k);
            }

            ui.add_space(16.0 * k);
            ui.horizontal(|ui| {
                if button(ui, "Удалить", BtnKind::Danger, k).clicked() {
                    delete = true;
                }
                if button(ui, "Закрыть", BtnKind::Ghost, k).clicked() {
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
        let mut changed = false;
        let k = self.settings.dialog_scale;
        let path = data_path().display().to_string();

        dialog(ctx, "settings", 460.0, k, self.dialog_anim, |ui| {
            if dialog_header(ui, "ПРОГРАММА", "Настройки", k) {
                close = true;
            }

            let max_h = ui.ctx().screen_rect().height() * 0.72;
            ScrollArea::vertical()
                .id_salt("lumora_settings_scroll")
                .scroll_bar_visibility(
                    egui::containers::scroll_area::ScrollBarVisibility::AlwaysVisible,
                )
                .max_height(max_h)
                .min_scrolled_height(max_h)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());

                    caption(ui, "ВИД", k);
                    ui.add_space(4.0 * k);
                    if chip(ui, "Минималистичный вид", self.settings.minimal, k).clicked() {
                        self.settings.minimal = !self.settings.minimal;
                        changed = true;
                    }
                    ui.add_space(4.0 * k);
                    ui.label(
                        RichText::new(
                            "Без градиентов и декора. Плавные анимации остаются.",
                        )
                        .size(10.5 * k)
                        .color(faint_color()),
                    );

                    ui.add_space(18.0 * k);
                    caption(ui, "МАСШТАБ ПРИЛОЖЕНИЯ", k);
                    ui.add_space(4.0 * k);
                    ui.horizontal_wrapped(|ui| {
                        for pct in [80, 90, 100, 110, 120, 130] {
                            let label = format!("{pct}%");
                            let selected =
                                (self.settings.ui_scale * 100.0).round() as i32 == pct;
                            if chip(ui, &label, selected, k).clicked() {
                                self.settings.ui_scale = pct as f32 / 100.0;
                                changed = true;
                            }
                        }
                    });
                    ui.add_space(4.0 * k);
                    ui.label(
                        RichText::new("Размер интерфейса и шрифтов.")
                            .size(10.5 * k)
                            .color(faint_color()),
                    );

                    ui.add_space(14.0 * k);
                    caption(ui, "ОКНА ДОБАВЛЕНИЯ", k);
                    ui.add_space(4.0 * k);
                    ui.horizontal_wrapped(|ui| {
                        for pct in [100, 110, 120, 130, 140, 150] {
                            let label = format!("{pct}%");
                            let selected =
                                (self.settings.dialog_scale * 100.0).round() as i32 == pct;
                            if chip(ui, &label, selected, k).clicked() {
                                self.settings.dialog_scale = pct as f32 / 100.0;
                                changed = true;
                            }
                        }
                    });
                    ui.add_space(4.0 * k);
                    ui.label(
                        RichText::new("Размер окон создания и подробностей.")
                            .size(10.5 * k)
                            .color(faint_color()),
                    );

                    if !self.settings.minimal {
                        ui.add_space(18.0 * k);
                        caption(ui, "ЦВЕТА", k);
                        ui.add_space(4.0 * k);
                        ui.label(
                            RichText::new("Единый стиль кнопок и надписей.")
                                .size(10.5 * k)
                                .color(faint_color()),
                        );

                        ui.add_space(14.0 * k);
                        caption(ui, "КНОПКИ", k);
                        ui.add_space(4.0 * k);
                        ui.horizontal(|ui| {
                            if chip(
                                ui,
                                "Цвет",
                                !self.settings.btn_gradient,
                                k,
                            )
                            .clicked()
                            {
                                self.settings.btn_gradient = false;
                                changed = true;
                            }
                            if chip(
                                ui,
                                "Градиент",
                                self.settings.btn_gradient,
                                k,
                            )
                            .clicked()
                            {
                                self.settings.btn_gradient = true;
                                changed = true;
                            }
                        });
                        ui.add_space(4.0 * k);
                        ui.horizontal(|ui| {
                            if ui
                                .color_edit_button_srgb(&mut self.settings.btn_from)
                                .changed()
                            {
                                changed = true;
                            }
                            ui.label(
                                RichText::new(if self.settings.btn_gradient {
                                    "Цвет 1"
                                } else {
                                    "Цвет"
                                })
                                .size(11.0 * k)
                                .color(muted_color()),
                            );
                            if self.settings.btn_gradient {
                                ui.add_space(12.0 * k);
                                if ui
                                    .color_edit_button_srgb(&mut self.settings.btn_to)
                                    .changed()
                                {
                                    changed = true;
                                }
                                ui.label(
                                    RichText::new("Цвет 2")
                                        .size(11.0 * k)
                                        .color(muted_color()),
                                );
                            }
                        });
                        ui.add_space(6.0 * k);
                        let _ = button(ui, "Пример кнопки", BtnKind::Primary, k);
                        ui.add_space(4.0 * k);
                        if button(
                            ui,
                            "Сбросить цвет кнопок",
                            BtnKind::Ghost,
                            k,
                        )
                        .clicked()
                        {
                            self.settings.btn_from = default_btn_from();
                            self.settings.btn_to = default_btn_to();
                            self.settings.btn_gradient = false;
                            changed = true;
                        }

                        ui.add_space(14.0 * k);
                        caption(ui, "НАДПИСИ", k);
                        ui.add_space(4.0 * k);
                        ui.horizontal(|ui| {
                            if chip(
                                ui,
                                "Цвет",
                                !self.settings.text_gradient,
                                k,
                            )
                            .clicked()
                            {
                                self.settings.text_gradient = false;
                                changed = true;
                            }
                            if chip(
                                ui,
                                "Градиент",
                                self.settings.text_gradient,
                                k,
                            )
                            .clicked()
                            {
                                self.settings.text_gradient = true;
                                changed = true;
                            }
                        });
                        ui.add_space(4.0 * k);
                        ui.horizontal(|ui| {
                            if ui
                                .color_edit_button_srgb(&mut self.settings.text_from)
                                .changed()
                            {
                                changed = true;
                            }
                            ui.label(
                                RichText::new(if self.settings.text_gradient {
                                    "Цвет 1"
                                } else {
                                    "Цвет"
                                })
                                .size(11.0 * k)
                                .color(muted_color()),
                            );
                            if self.settings.text_gradient {
                                ui.add_space(12.0 * k);
                                if ui
                                    .color_edit_button_srgb(&mut self.settings.text_to)
                                    .changed()
                                {
                                    changed = true;
                                }
                                ui.label(
                                    RichText::new("Цвет 2")
                                        .size(11.0 * k)
                                        .color(muted_color()),
                                );
                            }
                        });
                        ui.add_space(6.0 * k);
                        let (preview, _) = ui.allocate_exact_size(
                            vec2(ui.available_width(), 26.0 * k),
                            Sense::hover(),
                        );
                        paint_theme_text(
                            ui.painter(),
                            pos2(preview.left(), preview.center().y),
                            Align2::LEFT_CENTER,
                            "Пример надписи",
                            FontId::proportional(15.0 * k),
                            text_color(),
                        );
                        ui.add_space(4.0 * k);
                        if button(
                            ui,
                            "Сбросить цвет надписей",
                            BtnKind::Ghost,
                            k,
                        )
                        .clicked()
                        {
                            self.settings.text_from = default_text_from();
                            self.settings.text_to = default_text_to();
                            self.settings.text_gradient = false;
                            changed = true;
                        }

                        ui.add_space(18.0 * k);
                        caption(ui, "ФОН", k);
                        ui.add_space(4.0 * k);
                        ui.horizontal(|ui| {
                            if chip(
                                ui,
                                "Обычный",
                                !self.settings.bg_gradient,
                                k,
                            )
                            .clicked()
                            {
                                self.settings.bg_gradient = false;
                                changed = true;
                            }
                            if chip(
                                ui,
                                "Градиент",
                                self.settings.bg_gradient,
                                k,
                            )
                            .clicked()
                            {
                                self.settings.bg_gradient = true;
                                changed = true;
                            }
                        });
                        if self.settings.bg_gradient {
                            ui.add_space(6.0 * k);
                            ui.horizontal(|ui| {
                                if ui
                                    .color_edit_button_srgb(&mut self.settings.bg_from)
                                    .changed()
                                {
                                    changed = true;
                                }
                                ui.label(
                                    RichText::new("Цвет 1")
                                        .size(11.0 * k)
                                        .color(muted_color()),
                                );
                                ui.add_space(14.0 * k);
                                if ui
                                    .color_edit_button_srgb(&mut self.settings.bg_to)
                                    .changed()
                                {
                                    changed = true;
                                }
                                ui.label(
                                    RichText::new("Цвет 2")
                                        .size(11.0 * k)
                                        .color(muted_color()),
                                );
                            });
                            ui.add_space(4.0 * k);
                            if button(ui, "Сбросить фон", BtnKind::Ghost, k).clicked() {
                                self.settings.bg_from = default_bg_from();
                                self.settings.bg_to = default_bg_to();
                                changed = true;
                            }
                            ui.add_space(4.0 * k);
                            ui.label(
                                RichText::new(
                                    "Плавно переливается на фоне приложения.",
                                )
                                .size(10.5 * k)
                                .color(faint_color()),
                            );
                        }

                        ui.add_space(18.0 * k);
                        caption(ui, "НАЗВАНИЕ", k);
                    ui.add_space(4.0 * k);
                    let (preview, _) = ui.allocate_exact_size(
                        vec2(ui.available_width(), 44.0 * k),
                        Sense::hover(),
                    );
                    let phase = ui.input(|i| i.time) as f32 * 0.11;
                    paint_gradient_word(
                        ui.painter(),
                        preview.center(),
                        APP_NAME,
                        24.0 * k,
                        5.0 * k,
                        rgb(self.settings.title_from),
                        rgb(self.settings.title_to),
                        phase,
                    );
                    ui.add_space(6.0 * k);
                    ui.horizontal(|ui| {
                        if ui
                            .color_edit_button_srgb(&mut self.settings.title_from)
                            .changed()
                        {
                            changed = true;
                        }
                        ui.label(RichText::new("Начало").size(11.0 * k).color(muted_color()));
                        ui.add_space(14.0 * k);
                        if ui
                            .color_edit_button_srgb(&mut self.settings.title_to)
                            .changed()
                        {
                            changed = true;
                        }
                        ui.label(RichText::new("Конец").size(11.0 * k).color(muted_color()));
                    });
                    ui.add_space(4.0 * k);
                    if button(ui, "Сбросить цвета", BtnKind::Ghost, k).clicked() {
                        self.settings.title_from = default_title_from();
                        self.settings.title_to = default_title_to();
                        changed = true;
                    }
                    }

                    ui.add_space(18.0 * k);
                    caption(ui, "УВЕДОМЛЕНИЯ", k);
                    ui.add_space(4.0 * k);
                    ui.label(
                        RichText::new(
                            "Напоминания приходят, пока LUMORA запущена. Окно можно свернуть — \
                             проверка продолжится в фоне.",
                        )
                        .size(12.0 * k)
                        .color(muted_color()),
                    );
                    ui.add_space(6.0 * k);
                    if button(ui, "Проверить уведомление", BtnKind::Ghost, k).clicked() {
                        send_notification(APP_NAME, "Уведомления работают.");
                        self.settings_msg = "Уведомление отправлено.".to_string();
                    }

                    ui.add_space(18.0 * k);
                    caption(ui, "АВТОЗАПУСК", k);
                    ui.add_space(4.0 * k);
                    ui.label(
                        RichText::new("Запускать LUMORA свёрнутой при входе в Windows.")
                            .size(12.0 * k)
                            .color(muted_color()),
                    );
                    ui.add_space(6.0 * k);
                    if button(
                        ui,
                        if self.autostart {
                            "Выключить автозапуск"
                        } else {
                            "Включить автозапуск"
                        },
                        BtnKind::Ghost,
                        k,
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
                            self.settings_msg =
                                "Не удалось изменить автозапуск.".to_string();
                        }
                    }
                    ui.add_space(4.0 * k);
                    ui.label(
                        RichText::new(if self.autostart {
                            "Сейчас: включён"
                        } else {
                            "Сейчас: выключен"
                        })
                        .size(10.5 * k)
                        .color(faint_color()),
                    );

                    ui.add_space(18.0 * k);
                    caption(ui, "ФАЙЛ ДАННЫХ", k);
                    ui.add_space(4.0 * k);
                    Frame::new()
                        .fill(CARD)
                        .corner_radius(CornerRadius::same((9.0 * k) as u8))
                        .inner_margin(Margin::symmetric(
                            (12.0 * k) as i8,
                            (10.0 * k) as i8,
                        ))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add(
                                egui::Label::new(
                                    RichText::new(path.as_str())
                                        .size(11.0 * k)
                                        .color(muted_color()),
                                )
                                .selectable(true),
                            );
                        });
                    ui.add_space(4.0 * k);
                    ui.label(
                        RichText::new(
                            "Прикреплённые файлы лежат в папке lumora-files рядом с базой данных.",
                        )
                        .size(10.5 * k)
                        .color(faint_color()),
                    );
                    ui.add_space(6.0 * k);
                    ui.horizontal(|ui| {
                        if button(ui, "Открыть папку", BtnKind::Ghost, k).clicked() {
                            if let Some(dir) = data_path().parent() {
                                let _ =
                                    std::process::Command::new("explorer").arg(dir).spawn();
                            }
                        }
                        if button(ui, "Скопировать путь", BtnKind::Ghost, k).clicked() {
                            ui.ctx().copy_text(path.clone());
                            self.settings_msg = "Путь скопирован.".to_string();
                        }
                    });

                    if !self.settings_msg.is_empty() {
                        ui.add_space(10.0 * k);
                        ui.label(
                            RichText::new(self.settings_msg.as_str())
                                .size(11.0 * k)
                                .color(muted_color()),
                        );
                    }

                    ui.add_space(18.0 * k);
                    p_line(ui);
                    ui.add_space(10.0 * k);
                    ui.label(
                        RichText::new(format!("{APP_NAME} {APP_VERSION}"))
                            .size(11.0 * k)
                            .color(faint_color()),
                    );
                });
        });

        if changed {
            self.save_settings();
        }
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
    let id = Id::new(("window_button", kind));
    let resp = ui.interact(rect, id, Sense::click());
    let t = ui
        .ctx()
        .animate_bool_with_time(id, resp.hovered(), 0.13);
    let is_close = kind == 2;
    p.rect_filled(
        rect,
        CornerRadius::same(7),
        if is_close {
            lerp_color(Color32::TRANSPARENT, Color32::from_rgb(196, 43, 28), t)
        } else {
            lerp_color(Color32::TRANSPARENT, CARD_HOVER, t)
        },
    );
    let col = if is_close {
        lerp_color(muted_color(), Color32::WHITE, t)
    } else {
        lerp_color(muted_color(), text_color(), t)
    };
    let c = rect.center();
    let stroke = Stroke::new(1.2_f32, col);
    match kind {
        0 => {
            p.line_segment([c + vec2(-5.0, 0.0), c + vec2(5.0, 0.0)], stroke);
        }
        1 => {
            let r = Rect::from_center_size(c, Vec2::splat(9.0));
            p.line_segment([r.left_top(), r.right_top()], stroke);
            p.line_segment([r.right_top(), r.right_bottom()], stroke);
            p.line_segment([r.right_bottom(), r.left_bottom()], stroke);
            p.line_segment([r.left_bottom(), r.left_top()], stroke);
        }
        _ => {
            p.line_segment(
                [c + vec2(-4.5, -4.5), c + vec2(4.5, 4.5)],
                stroke,
            );
            p.line_segment(
                [c + vec2(4.5, -4.5), c + vec2(-4.5, 4.5)],
                stroke,
            );
        }
    }
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

// ───────────────────────── Плитки и заголовки колонок ─────────────────────────

fn column_header(ui: &mut egui::Ui, title: &str, count: usize) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
    let p = ui.painter().clone();
    let font = FontId::proportional(10.5);
    paint_theme_text(
        &p,
        pos2(rect.left(), rect.center().y),
        Align2::LEFT_CENTER,
        title,
        font.clone(),
        muted_color(),
    );
    let title_w = p
        .layout_no_wrap(title.to_string(), font, muted_color())
        .size()
        .x;
    p.text(
        pos2(rect.left() + title_w + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        count.to_string(),
        FontId::proportional(10.0),
        faint_color(),
    );
    ui.add_space(8.0);
}

fn categories_button(ui: &mut egui::Ui, count: usize) -> egui::Response {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 58.0), Sense::click());
    let t = ui
        .ctx()
        .animate_bool_with_time(Id::new("categories_button"), resp.hovered(), 0.13);
    let p = ui.painter();
    p.rect_filled(
        rect,
        CornerRadius::same(13),
        lerp_color(BORDER, button_color(), t * 0.7),
    );
    p.rect_filled(
        rect.shrink(1.0),
        CornerRadius::same(12),
        lerp_color(CARD, CARD_HOVER, t),
    );

    let c = pos2(rect.left() + 24.0, rect.center().y);
    let icon_col = lerp_color(faint_color(), button_color(), 0.35 + 0.65 * t);
    for (dx, dy) in [(-4.5, -4.5), (0.5, -4.5), (-4.5, 0.5), (0.5, 0.5)] {
        p.rect_filled(
            Rect::from_min_size(
                pos2(c.x + dx, c.y + dy),
                Vec2::splat(4.0),
            ),
            CornerRadius::same(1),
            icon_col,
        );
    }

    let text_painter = p.with_clip_rect(Rect::from_min_max(
        pos2(rect.left() + 46.0, rect.top()),
        pos2(rect.right() - 48.0, rect.bottom()),
    ));
    paint_theme_text(
        &text_painter,
        pos2(rect.left() + 46.0, rect.center().y),
        Align2::LEFT_CENTER,
        "Открыть категории",
        FontId::proportional(13.5),
        text_color(),
    );

    p.text(
        pos2(rect.right() - 36.0, rect.center().y),
        Align2::RIGHT_CENTER,
        count.to_string(),
        FontId::proportional(10.5),
        faint_color(),
    );

    let chev = pos2(rect.right() - 15.0, rect.center().y);
    let chev_col = lerp_color(faint_color(), button_color(), 0.35 + 0.65 * t);
    p.line_segment(
        [
            pos2(chev.x - 3.0, chev.y - 5.0),
            pos2(chev.x + 2.0, chev.y),
        ],
        Stroke::new(1.4_f32, chev_col),
    );
    p.line_segment(
        [
            pos2(chev.x + 2.0, chev.y),
            pos2(chev.x - 3.0, chev.y + 5.0),
        ],
        Stroke::new(1.4_f32, chev_col),
    );

    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn entries_label(n: usize) -> String {
    let word = if n % 10 == 1 && n % 100 != 11 {
        "запись"
    } else if (2..=4).contains(&(n % 10)) && !(12..=14).contains(&(n % 100)) {
        "записи"
    } else {
        "записей"
    };
    format!("{n} {word}")
}

fn category_row(
    ui: &mut egui::Ui,
    category: Option<&Category>,
    count: usize,
    k: f32,
    can_delete: bool,
) -> (bool, bool, bool) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 58.0 * k), Sense::hover());
    let key = category.map(|c| c.id);
    let row_id = ui.id().with(("category_open", key));
    let row = ui.interact(rect, row_id, Sense::click());
    let t = ui
        .ctx()
        .animate_bool_with_time(row_id.with("hover"), row.hovered(), 0.13);
    let p = ui.painter();
    p.rect_filled(
        rect,
        CornerRadius::same((11.0 * k) as u8),
        lerp_color(BORDER, button_color(), t * 0.6),
    );
    p.rect_filled(
        rect.shrink(1.0),
        CornerRadius::same((10.0 * k) as u8),
        lerp_color(CARD, CARD_HOVER, t),
    );

    let name = category
        .map(|c| c.name.as_str())
        .unwrap_or("Без категории");
    let clip = Rect::from_min_max(
        pos2(rect.left() + 16.0 * k, rect.top()),
        pos2(
            rect.right() - if can_delete { 84.0 } else { 56.0 } * k,
            rect.bottom(),
        ),
    );
    let text_painter = p.with_clip_rect(clip);
    paint_theme_text(
        &text_painter,
        pos2(rect.left() + 16.0 * k, rect.top() + 22.0 * k),
        Align2::LEFT_CENTER,
        name,
        FontId::proportional(14.0 * k),
        text_color(),
    );
    p.text(
        pos2(rect.left() + 16.0 * k, rect.top() + 41.0 * k),
        Align2::LEFT_CENTER,
        entries_label(count),
        FontId::proportional(10.0 * k),
        muted_color(),
    );

    let mut remove = false;
    let mut delete_hovered = false;
    if can_delete {
        let del_rect = Rect::from_center_size(
            pos2(rect.right() - 58.0 * k, rect.center().y),
            Vec2::splat(26.0 * k),
        );
        let del_id = ui.id().with(("category_delete", key));
        let del = ui.interact(del_rect, del_id, Sense::click());
        let del_t = ui
            .ctx()
            .animate_bool_with_time(del_id.with("hover"), del.hovered(), 0.12);
        p.rect_filled(
            del_rect,
            CornerRadius::same((7.0 * k) as u8),
            lerp_color(Color32::TRANSPARENT, Color32::from_rgb(42, 22, 24), del_t),
        );
        let dc = del_rect.center();
        let dcol = lerp_color(faint_color(), DANGER, del_t);
        p.line_segment(
            [
                dc + vec2(-4.0 * k, -4.0 * k),
                dc + vec2(4.0 * k, 4.0 * k),
            ],
            Stroke::new(1.3_f32, dcol),
        );
        p.line_segment(
            [
                dc + vec2(4.0 * k, -4.0 * k),
                dc + vec2(-4.0 * k, 4.0 * k),
            ],
            Stroke::new(1.3_f32, dcol),
        );
        delete_hovered = del.hovered();
        remove = del.clicked();
        del.on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Удалить категорию");
    }

    let btn = Rect::from_center_size(
        pos2(rect.right() - 26.0 * k, rect.center().y),
        Vec2::splat(32.0 * k),
    );
    let id = ui.id().with(("category_add_data", key));
    let resp = ui.interact(btn, id, Sense::click());
    let t2 = ui
        .ctx()
        .animate_bool_with_time(id, resp.hovered(), 0.13);
    p.rect_filled(
        btn,
        CornerRadius::same((8.0 * k) as u8),
        lerp_color(BORDER, button_color(), 0.2 + 0.65 * t2),
    );
    p.rect_filled(
        btn.shrink(1.0 * k),
        CornerRadius::same((7.0 * k) as u8),
        lerp_color(FIELD, CARD_HOVER, t2),
    );
    let c = btn.center();
    let col = lerp_color(muted_color(), button_color(), 0.4 + 0.6 * t2);
    p.line_segment(
        [c + vec2(-6.0 * k, 0.0), c + vec2(6.0 * k, 0.0)],
        Stroke::new(1.5_f32, col),
    );
    p.line_segment(
        [c + vec2(0.0, -6.0 * k), c + vec2(0.0, 6.0 * k)],
        Stroke::new(1.5_f32, col),
    );

    let add_hovered = resp.hovered();
    let add = resp
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Добавить данные")
        .clicked();
    let open = row.clicked() && !add_hovered && !delete_hovered;
    (open, add, remove)
}

fn add_tile(ui: &mut egui::Ui, salt: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(58.0), Sense::click());
    let t = ui
        .ctx()
        .animate_bool_with_time(Id::new(("add_tile", salt)), resp.hovered(), 0.13);
    let p = ui.painter();
    p.rect_filled(
        rect,
        CornerRadius::same(13),
        lerp_color(BORDER, button_color(), 0.2 + 0.65 * t),
    );
    p.rect_filled(
        rect.shrink(1.0),
        CornerRadius::same(12),
        lerp_color(CARD, CARD_HOVER, t),
    );
    let c = rect.center();
    let col = lerp_color(muted_color(), button_color(), 0.4 + 0.6 * t);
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

fn attachment_row(ui: &mut egui::Ui, a: &Attachment, k: f32) -> (bool, bool) {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 50.0 * k), Sense::click());
    let t = ui.ctx().animate_bool_with_time(
        Id::new(("attachment_row", &a.file)),
        resp.hovered(),
        0.13,
    );
    let p = ui.painter();
    p.rect_filled(
        rect,
        CornerRadius::same((10.0 * k) as u8),
        lerp_color(BORDER, BORDER_HOVER, t),
    );
    p.rect_filled(
        rect.shrink(1.0),
        CornerRadius::same((9.0 * k) as u8),
        lerp_color(CARD, CARD_HOVER, t),
    );

    let icon = Rect::from_center_size(
        pos2(rect.left() + 24.0 * k, rect.center().y),
        Vec2::splat(28.0 * k),
    );
    p.rect_filled(
        icon,
        CornerRadius::same((7.0 * k) as u8),
        lerp_color(FIELD, CARD_HOVER, t),
    );
    let (short, full) = attachment_kind(&a.name);
    p.text(
        icon.center(),
        Align2::CENTER_CENTER,
        short,
        FontId::proportional(8.5 * k),
        lerp_color(faint_color(), muted_color(), t),
    );

    let text_left = rect.left() + 44.0 * k;
    let text_right = (rect.right() - 46.0 * k).max(text_left + 10.0);
    let clip = Rect::from_min_max(
        pos2(text_left, rect.top()),
        pos2(text_right, rect.bottom()),
    );
    p.with_clip_rect(clip).text(
        pos2(text_left, rect.top() + 19.0 * k),
        Align2::LEFT_CENTER,
        &a.name,
        FontId::proportional(12.0 * k),
        lerp_color(text_color(), Color32::WHITE, t * 0.4),
    );
    p.with_clip_rect(clip).text(
        pos2(text_left, rect.top() + 35.0 * k),
        Align2::LEFT_CENTER,
        full,
        FontId::proportional(9.5 * k),
        lerp_color(muted_color(), text_color(), t * 0.4),
    );

    let del_rect = Rect::from_center_size(
        pos2(rect.right() - 17.0 * k, rect.center().y),
        Vec2::splat(26.0 * k),
    );
    let del_id = ui.id().with(("delete_attachment", &a.file));
    let del = ui.interact(del_rect, del_id, Sense::click());
    let del_t = ui
        .ctx()
        .animate_bool_with_time(del_id.with("hover"), del.hovered(), 0.12);
    p.rect_filled(
        del_rect,
        CornerRadius::same((7.0 * k) as u8),
        lerp_color(Color32::TRANSPARENT, Color32::from_rgb(42, 22, 24), del_t),
    );
    let c = del_rect.center();
    let col = lerp_color(faint_color(), DANGER, del_t);
    p.line_segment(
        [
            c + vec2(-4.0 * k, -4.0 * k),
            c + vec2(4.0 * k, 4.0 * k),
        ],
        Stroke::new(1.3_f32, col),
    );
    p.line_segment(
        [
            c + vec2(4.0 * k, -4.0 * k),
            c + vec2(-4.0 * k, 4.0 * k),
        ],
        Stroke::new(1.3_f32, col),
    );

    p.text(
        pos2(rect.right() - 38.0 * k, rect.center().y),
        Align2::RIGHT_CENTER,
        "открыть",
        FontId::proportional(9.0 * k),
        lerp_color(faint_color(), muted_color(), t),
    );

    (resp.clicked() && !del.hovered(), del.clicked())
}

fn data_card(ui: &mut egui::Ui, id: u32, title: &str) -> egui::Response {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 54.0), Sense::click());
    let t = ui
        .ctx()
        .animate_bool_with_time(Id::new(("data_card", id)), resp.hovered(), 0.13);
    let p = ui.painter();
    p.rect_filled(
        rect,
        CornerRadius::same(11),
        lerp_color(BORDER, button_color(), t * 0.7),
    );
    p.rect_filled(
        rect.shrink(1.0),
        CornerRadius::same(10),
        lerp_color(CARD, CARD_HOVER, t),
    );
    let text_painter = p.with_clip_rect(rect.shrink2(vec2(16.0, 0.0)));
    paint_theme_text(
        &text_painter,
        pos2(rect.left() + 16.0, rect.center().y),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(14.5),
        lerp_color(text_color(), Color32::WHITE, t * 0.35),
    );
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn reminder_card(ui: &mut egui::Ui, id: u32, r: &Reminder) -> egui::Response {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 64.0), Sense::click());
    let t = ui
        .ctx()
        .animate_bool_with_time(Id::new(("reminder_card", id)), resp.hovered(), 0.13);
    let p = ui.painter();
    p.rect_filled(
        rect,
        CornerRadius::same(11),
        lerp_color(BORDER, button_color(), t * 0.7),
    );
    p.rect_filled(
        rect.shrink(1.0),
        CornerRadius::same(10),
        lerp_color(CARD, CARD_HOVER, t),
    );
    let clip = rect.shrink2(vec2(16.0, 0.0));
    let text_painter = p.with_clip_rect(clip);
    if r.fired {
        p.with_clip_rect(clip).text(
            pos2(rect.left() + 16.0, rect.top() + 22.0),
            Align2::LEFT_CENTER,
            &r.title,
            FontId::proportional(14.5),
            muted_color(),
        );
    } else {
        paint_theme_text(
            &text_painter,
            pos2(rect.left() + 16.0, rect.top() + 22.0),
            Align2::LEFT_CENTER,
            &r.title,
            FontId::proportional(14.5),
            lerp_color(text_color(), Color32::WHITE, t * 0.35),
        );
    }
    let date_color = if r.fired { faint_color() } else { muted_color() };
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
        lerp_color(date_color, text_color(), t * 0.3),
    );
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

// ───────────────────────── Приложение: кадр ─────────────────────────

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        set_palette(Palette::from_settings(&self.settings));
        let theme_text = text_color();
        if self.theme_text_applied != theme_text {
            ctx.style_mut(|style| {
                style.visuals.override_text_color = Some(theme_text);
                style.visuals.widgets.inactive.fg_stroke.color = theme_text;
                style.visuals.widgets.hovered.fg_stroke.color = theme_text;
                style.visuals.widgets.active.fg_stroke.color = theme_text;
            });
            self.theme_text_applied = theme_text;
        }

        let zoom = self.settings.ui_scale;
        if (ctx.zoom_factor() - zoom).abs() > 0.001 {
            ctx.set_zoom_factor(zoom);
        }

        // Плавные анимации нужны только когда включён хотя бы один градиент.
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        let animated = !self.settings.minimal || bg_gradient_active(&self.settings);
        ctx.request_repaint_after(if focused && animated {
            Duration::from_millis(45)
        } else {
            Duration::from_secs(1)
        });

        paint_background(ctx, &self.settings);

        if self.start_minimized {
            self.start_minimized = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            match self.overlay {
                Overlay::DataForm => {
                    let back = self.d_back;
                    self.d_back = Overlay::None;
                    self.overlay = back;
                }
                Overlay::DataView => {
                    let back = self.data_view_back;
                    self.data_view_back = Overlay::None;
                    self.overlay = back;
                }
                Overlay::CategoryView => self.overlay = Overlay::Categories,
                Overlay::Categories
                | Overlay::ReminderForm
                | Overlay::ReminderView
                | Overlay::Settings => self.overlay = Overlay::None,
                Overlay::None => {}
            }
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

        let (entries, mut reminders, categories, error, alerts) = {
            let g = lock(&self.shared);
            (
                g.store.entries.clone(),
                g.store.reminders.clone(),
                g.store.categories.clone(),
                g.error.clone(),
                g.alerts.clone(),
            )
        };
        reminders.sort_by_key(|r| (r.fired, r.when));

        self.header(ctx);

        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(if bg_gradient_active(&self.settings) {
                        Color32::TRANSPARENT
                    } else {
                        BG
                    })
                    .inner_margin(Margin::symmetric(40, 24)),
            )
            .show(ctx, |ui| {
                self.banners_ui(ui, &error, &alerts);

                ui.spacing_mut().item_spacing.x = 26.0;
                ui.columns(2, |cols| {
                    self.data_column(&mut cols[0], &entries, &categories);
                    self.reminder_column(&mut cols[1], &reminders);
                });
            });

        let now = ctx.input(|i| i.time);
        if self.overlay != self.prev_overlay {
            self.prev_overlay = self.overlay;
            if self.overlay != Overlay::None {
                self.dialog_start = now;
            }
        }
        let raw = (((now - self.dialog_start) / 0.16) as f32).clamp(0.0, 1.0);
        self.dialog_anim = 1.0 - (1.0 - raw).powi(3);

        self.overlays(ctx, &entries, &reminders, &categories);
    }
}

fn load_icon() -> Option<egui::IconData> {
    let image = image::load_from_memory(include_bytes!("../icon.png")).ok()?;
    let rgba = image.to_rgba8();
    let (width, height) = rgba.dimensions();
    Some(egui::IconData {
        rgba: rgba.into_raw(),
        width,
        height,
    })
}

fn main() -> eframe::Result<()> {
    let minimized = std::env::args().any(|a| a == "--minimized");
    let shared: SharedRef = Arc::new(Mutex::new(Shared::load()));

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1280.0, 860.0])
        .with_min_inner_size([960.0, 640.0])
        .with_decorations(false)
        .with_title(APP_NAME);
    if let Some(icon) = load_icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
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
