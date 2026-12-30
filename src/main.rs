//! Crosshair: a crosshair in the middle of the screen, above games, that
//! clicks go through.
//!
//! Its look (style, size, thickness, gap, center dot, color, outline,
//! opacity), where it sits and on which screen are changed from the control
//! center or with `mochi ipc crosshair`, and kept in
//! `$XDG_STATE_HOME/mochi/crosshair.json`. `reset` puts the default look
//! back in the middle.

mod look;
mod overlay;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use mochi_sdk::{ModuleCommand, ModuleCtx, ModuleEvent, Value, json};
use serde::{Deserialize, Serialize};
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::look::{Look, Style};
use crate::overlay::Frame;

/// How long after a change it's saved, so a slider dragged across its
/// range writes the file once.
const SAVE_AFTER: Duration = Duration::from_secs(2);
/// How far from the center it may go, in logical pixels.
const OFFSET_MAX: i32 = 2000;
/// The first wait before starting the overlay again after it stopped. Each
/// failure in a row doubles it, up to `RETRY_MAX`.
const RETRY_FIRST: Duration = Duration::from_secs(1);
const RETRY_MAX: Duration = Duration::from_secs(60);
/// An overlay that ran this long before it stopped starts again after
/// `RETRY_FIRST`.
const STEADY: Duration = Duration::from_secs(60);

/// What's kept between runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    visible: bool,
    /// `focused`, `all`, or a screen's connector name like `DP-2`.
    screen: String,
    /// From the screen's center: right and down are positive.
    offset: (i32, i32),
    look: Look,
}

impl Default for Saved {
    fn default() -> Self {
        Self {
            visible: true,
            screen: "focused".to_owned(),
            offset: (0, 0),
            look: Look::default(),
        }
    }
}

struct Crosshair {
    saved: Saved,
    /// The running overlay; `None` while it's down.
    frames: Option<smithay_client_toolkit::reexports::calloop::channel::Sender<Frame>>,
    /// Counts the overlays started, so a late word from a stopped one is
    /// told apart from the running one.
    generation: u64,
    /// Where overlays say they stopped.
    stopped: mpsc::UnboundedSender<(u64, String)>,
    /// When the running overlay started.
    started: Option<Instant>,
    /// When to start the overlay again, while it's down.
    retry: Option<Instant>,
    /// The wait before the next start after a failure.
    backoff: Duration,
    /// The last frame sent, to send only changes.
    sent: Option<Frame>,
    /// The look's preview for the page: the look, the file and its side.
    preview: Option<(Look, PathBuf, i32)>,
    /// Each preview gets a new name, so the page never shows an old one
    /// from its cache.
    previews: u64,
    problem: Option<String>,
    /// When to save the changes not saved yet; `None` when there are none.
    save_at: Option<Instant>,
}

fn main() -> std::process::ExitCode {
    mochi_sdk::run(run)
}

async fn run(mut ctx: ModuleCtx) -> Result<(), mochi_sdk::Error> {
    let (stopped, mut reported) = mpsc::unbounded_channel();
    let mut crosshair = Crosshair {
        saved: load(),
        frames: None,
        generation: 0,
        stopped,
        started: None,
        retry: None,
        backoff: RETRY_FIRST,
        sent: None,
        preview: None,
        previews: 0,
        problem: None,
        save_at: None,
    };
    crosshair.start(&ctx);

    let mut compositor = ctx.compositor_changes();
    // mochid's SIGTERM when it goes away: save before going too.
    let mut terminate = signal(SignalKind::terminate())?;
    loop {
        tokio::select! {
            event = ctx.next_event() => match event {
                None => break,
                Some(ModuleEvent::Command(command)) => crosshair.command(&ctx, command),
                Some(_) => {}
            },
            Some((generation, problem)) = reported.recv() => {
                // A late word from an overlay already counted as stopped.
                if generation == crosshair.generation && crosshair.frames.is_some() {
                    crosshair.overlay_stopped(&ctx, problem);
                }
            }
            () = until(crosshair.retry) => crosshair.start(&ctx),
            // A screen plugged in, or the focus moved to another screen.
            Ok(()) = compositor.changed() => {
                if crosshair.apply(&ctx) {
                    crosshair.publish(&ctx);
                }
            }
            () = until(crosshair.save_at) => crosshair.save(),
            _ = terminate.recv() => break,
        }
    }
    crosshair.save();
    Ok(())
}

impl Crosshair {
    /// Starts the overlay and shows the crosshair on it, or plans the next
    /// try.
    fn start(&mut self, ctx: &ModuleCtx) {
        self.retry = None;
        self.generation += 1;
        match overlay::start(self.generation, self.stopped.clone()) {
            Ok(frames) => {
                self.frames = Some(frames);
                self.started = Some(Instant::now());
                self.problem = None;
                // The new overlay shows nothing yet.
                self.sent = None;
                self.apply(ctx);
                self.publish(ctx);
            }
            Err(error) => self.overlay_stopped(ctx, error),
        }
    }

    /// The overlay is down, or didn't start: say so, and start it again
    /// later, waiting longer after each failure in a row.
    fn overlay_stopped(&mut self, ctx: &ModuleCtx, problem: String) {
        eprintln!("no crosshair: {problem}");
        self.frames = None;
        if self.started.take().is_some_and(|at| at.elapsed() >= STEADY) {
            self.backoff = RETRY_FIRST;
        }
        self.retry = Some(Instant::now() + self.backoff);
        self.backoff = (self.backoff * 2).min(RETRY_MAX);
        self.problem = Some(problem);
        self.publish(ctx);
    }

    fn command(&mut self, ctx: &ModuleCtx, command: ModuleCommand) {
        let action = command.action.clone();
        let args = &command.args;
        let text = |name: &str| args.str(name).unwrap_or_default().to_owned();
        let look = &mut self.saved.look;
        let result: Result<(), String> = match action.as_str() {
            "toggle" => {
                self.saved.visible = !self.saved.visible;
                Ok(())
            }
            "show" => {
                self.saved.visible = true;
                Ok(())
            }
            "hide" => {
                self.saved.visible = false;
                Ok(())
            }
            "style" => Style::parse(&text("style"))
                .map(|style| look.style = style)
                .ok_or_else(|| "pick cross, t, x, circle or dot".to_owned()),
            "next" => {
                look.style = look.style.next();
                Ok(())
            }
            "size" => number(&text("value"), &mut look.size, look::SIZE),
            "thickness" => number(&text("value"), &mut look.thickness, look::THICKNESS),
            "gap" => number(&text("value"), &mut look.gap, look::GAP),
            "outline" => number(&text("value"), &mut look.outline, look::OUTLINE),
            "opacity" => number(&text("value"), &mut look.opacity, look::OPACITY),
            "dot" => match text("state").as_str() {
                "on" => {
                    look.dot = true;
                    Ok(())
                }
                "off" => {
                    look.dot = false;
                    Ok(())
                }
                _ => {
                    look.dot = !look.dot;
                    Ok(())
                }
            },
            "color" => {
                let color = text("color");
                look::parse_color(&color)
                    .map(|[r, g, b]| look.color = format!("#{r:02x}{g:02x}{b:02x}"))
                    .ok_or_else(|| format!("{color:?} isn't a color: give #rrggbb, like #ff0000"))
            }
            "move" => {
                let (x, y) = self.saved.offset;
                let dx = args.int("dx").unwrap_or(0);
                let dy = args.int("dy").unwrap_or(0);
                self.saved.offset = (
                    clamp_axis(i64::from(x).saturating_add(dx)),
                    clamp_axis(i64::from(y).saturating_add(dy)),
                );
                Ok(())
            }
            "position" => {
                self.saved.offset = (
                    clamp_axis(args.int("x").unwrap_or(0)),
                    clamp_axis(args.int("y").unwrap_or(0)),
                );
                Ok(())
            }
            "center" => {
                self.saved.offset = (0, 0);
                Ok(())
            }
            "screen" => {
                let screen = text("screen");
                let known = screen_names(ctx);
                if screen == "focused" || screen == "all" || known.contains(&screen) {
                    self.saved.screen = screen;
                    Ok(())
                } else {
                    Err(format!(
                        "no screen named {screen}; give focused, all or one of {}",
                        known.join(", ")
                    ))
                }
            }
            "reset" => {
                self.saved.look = Look::default();
                self.saved.offset = (0, 0);
                Ok(())
            }
            "status" => return command.answer(Ok(self.status(ctx))),
            other => Err(format!("crosshair has no action {other}")),
        };
        if result.is_ok() {
            self.save_at
                .get_or_insert_with(|| Instant::now() + SAVE_AFTER);
            self.apply(ctx);
            self.publish(ctx);
        }
        command.reply(result);
    }

    /// The screens it shows on now.
    fn screens(&self, ctx: &ModuleCtx) -> Vec<String> {
        if !self.saved.visible {
            return Vec::new();
        }
        let names = screen_names(ctx);
        match self.saved.screen.as_str() {
            "all" => names,
            "focused" => ctx
                .compositor()
                .focused_output
                .filter(|name| names.contains(name))
                .or_else(|| names.first().cloned())
                .into_iter()
                .collect(),
            name => names.into_iter().filter(|n| n == name).collect(),
        }
    }

    /// Writes the page's preview when the look changed.
    fn write_preview(&mut self, ctx: &ModuleCtx) {
        let look = &self.saved.look;
        if self
            .preview
            .as_ref()
            .is_some_and(|(drawn, _, _)| drawn == look)
        {
            return;
        }
        let Some((side, png)) = look::preview(look) else {
            return;
        };
        self.previews += 1;
        let path = ctx
            .data_dir()
            .join(format!("preview-{}.png", self.previews));
        if let Err(error) = std::fs::write(&path, png) {
            eprintln!("cannot write the preview: {error}");
            return;
        }
        if let Some((_, old, _)) = self.preview.replace((look.clone(), path, side)) {
            let _ = std::fs::remove_file(old);
        }
    }

    /// Sends the overlay what to show, when that changed. Says whether it did.
    fn apply(&mut self, ctx: &ModuleCtx) -> bool {
        self.write_preview(ctx);
        let frame = Frame {
            look: self.saved.look.clone(),
            offset: self.saved.offset,
            screens: self.screens(ctx),
        };
        if self.sent.as_ref() == Some(&frame) {
            return false;
        }
        let lost = self
            .frames
            .as_ref()
            .is_some_and(|frames| frames.send(frame.clone()).is_err());
        self.sent = Some(frame);
        if lost {
            self.overlay_stopped(ctx, "the crosshair's overlay stopped".to_owned());
        }
        true
    }

    fn payload(&self, ctx: &ModuleCtx) -> Value {
        let look = &self.saved.look;
        json!({
            "available": self.frames.is_some(),
            "problem": self.problem,
            "visible": self.saved.visible,
            "screen": self.saved.screen,
            "screens": screen_names(ctx),
            "showing": self.sent.as_ref().map(|frame| frame.screens.clone()).unwrap_or_default(),
            "offset_x": self.saved.offset.0,
            "offset_y": self.saved.offset.1,
            "style": look.style.name(),
            "styles": Style::ALL.map(Style::name),
            "size": look.size,
            "thickness": look.thickness,
            "gap": look.gap,
            "dot": look.dot,
            "color": look.color,
            "outline": look.outline,
            "opacity": look.opacity,
            "preview": self.preview.as_ref().map(|(_, path, _)| path.display().to_string()),
            "preview_side": self.preview.as_ref().map(|(_, _, side)| *side),
            "limits": {
                "size": look::SIZE,
                "thickness": look::THICKNESS,
                "gap": look::GAP,
                "outline": look::OUTLINE,
                "opacity": look::OPACITY,
                "offset": [-OFFSET_MAX, OFFSET_MAX],
            },
        })
    }

    fn publish(&self, ctx: &ModuleCtx) {
        ctx.publish_state(self.payload(ctx));
    }

    fn status(&self, ctx: &ModuleCtx) -> String {
        let look = &self.saved.look;
        let showing = self.screens(ctx);
        let mut lines = vec![
            if showing.is_empty() {
                "hidden".to_owned()
            } else {
                format!("shown on {}", showing.join(", "))
            },
            format!(
                "{} {}, size {}, thickness {}, gap {}{}, outline {}, opacity {}%",
                look.style.name(),
                look.color,
                look.size,
                look.thickness,
                look.gap,
                if look.dot { ", dot" } else { "" },
                look.outline,
                look.opacity
            ),
            format!(
                "screen {}, offset {} {}",
                self.saved.screen, self.saved.offset.0, self.saved.offset.1
            ),
        ];
        if let Some(problem) = &self.problem {
            lines.push(problem.clone());
        }
        lines.join("\n")
    }

    fn save(&mut self) {
        if self.save_at.take().is_none() {
            return;
        }
        let path = state_file();
        let text = serde_json::to_string_pretty(&self.saved).unwrap_or_default();
        if let Err(error) = write_whole(&path, &(text + "\n")) {
            eprintln!("cannot save to {}: {error}", path.display());
        }
    }
}

/// `12` sets it, `+2` and `-2` move it; kept in `limits`. Any whole number
/// is taken, however large: it ends up at the nearest limit.
fn number(text: &str, value: &mut i32, limits: (i32, i32)) -> Result<(), String> {
    let text = text.trim().trim_end_matches('%');
    let unsigned = |digits: &str| {
        let whole = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
        whole.then(|| digits.parse::<i64>().unwrap_or(i64::MAX))
    };
    let current = i64::from(*value);
    let parsed = match text.as_bytes().first() {
        Some(b'+') => unsigned(&text[1..]).map(|delta| current.saturating_add(delta)),
        Some(b'-') => unsigned(&text[1..]).map(|delta| current.saturating_sub(delta)),
        _ => unsigned(text),
    };
    let new = parsed.ok_or_else(|| format!("{text:?} isn't a number: give 8, +2 or -2"))?;
    *value = clamp_to(new, limits);
    Ok(())
}

/// `value` kept in `limits`, which fit in an i32.
fn clamp_to(value: i64, (min, max): (i32, i32)) -> i32 {
    // In range after the clamp, so the conversion can't fail.
    i32::try_from(value.clamp(i64::from(min), i64::from(max))).unwrap_or(min)
}

/// One axis of the offset, kept within `OFFSET_MAX` of the center.
fn clamp_axis(value: i64) -> i32 {
    clamp_to(value, (-OFFSET_MAX, OFFSET_MAX))
}

fn clamp_offset((x, y): (i32, i32)) -> (i32, i32) {
    (clamp_axis(x.into()), clamp_axis(y.into()))
}

/// The compositor's screens, leaving out Mochi's own virtual ones.
fn screen_names(ctx: &ModuleCtx) -> Vec<String> {
    ctx.compositor()
        .outputs
        .into_iter()
        .map(|output| output.name)
        .filter(|name| !name.starts_with("MOCHI-"))
        .collect()
}

/// Waits until `at`, or forever without one.
async fn until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

/// Writes `text` to a file next to `path`, then renames it over `path`, so
/// `path` holds the old text or the new, never half of it.
fn write_whole(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".tmp");
    let temporary = path.with_file_name(name);
    let mut file = std::fs::File::create(&temporary)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    std::fs::rename(&temporary, path)
}

fn state_file() -> PathBuf {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state")
        });
    base.join("mochi/crosshair.json")
}

/// The saved state, kept in range; the default when missing or broken.
fn load() -> Saved {
    let path = state_file();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Saved::default();
    };
    match serde_json::from_str::<Saved>(&text) {
        Ok(saved) => Saved {
            look: saved.look.clamped(),
            offset: clamp_offset(saved.offset),
            ..saved
        },
        Err(error) => {
            eprintln!("ignoring {}: {error}", path.display());
            Saved::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_absolute_or_relative_and_kept_in_range() {
        let mut value = 8;
        number("12", &mut value, look::SIZE).unwrap();
        assert_eq!(value, 12);
        number("+2", &mut value, look::SIZE).unwrap();
        assert_eq!(value, 14);
        number("-20", &mut value, look::SIZE).unwrap();
        assert_eq!(value, 0);
        number("999", &mut value, look::SIZE).unwrap();
        assert_eq!(value, 64);
        assert!(number("big", &mut value, look::SIZE).is_err());
    }

    #[test]
    fn huge_numbers_stop_at_the_limits() {
        let mut value = 8;
        number("+2147483647", &mut value, look::SIZE).unwrap();
        assert_eq!(value, 64);
        number("-99999999999999999999999", &mut value, look::SIZE).unwrap();
        assert_eq!(value, 0);
        number("4294967300", &mut value, look::SIZE).unwrap();
        assert_eq!(value, 64);
        assert!(number("+-3", &mut value, look::SIZE).is_err());
        assert_eq!(clamp_axis(i64::MAX), OFFSET_MAX);
        assert_eq!(clamp_axis(i64::from(i32::MAX) + 5), OFFSET_MAX);
        assert_eq!(clamp_axis(i64::MIN), -OFFSET_MAX);
    }

    #[test]
    fn a_whole_write_replaces_the_file_and_leaves_no_temporary() {
        let dir = std::env::temp_dir().join(format!("crosshair-test-{}", std::process::id()));
        let path = dir.join("state/crosshair.json");
        write_whole(&path, "one\n").unwrap();
        write_whole(&path, "two\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "two\n");
        let names: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["crosshair.json"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_saved_state_reads_back_with_defaults_for_what_it_lacks() {
        let saved: Saved =
            serde_json::from_str(r#"{"visible": false, "look": {"style": "x"}}"#).unwrap();
        assert!(!saved.visible);
        assert_eq!(saved.screen, "focused");
        assert_eq!(saved.look.style, Style::X);
        assert_eq!(saved.look.size, Look::default().size);
    }
}
