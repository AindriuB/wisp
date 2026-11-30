//! Body sub-tab: Pretty|Raw toggle, paged raw viewer and Save.

use std::io::Write as _;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    ClipboardItem, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, Pixels, Render, ScrollStrategy, SharedString, Size,
    Styled, StyledText, Subscription, Window, canvas, div, px, size,
};
use gpui_component::IconName;
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::HighlightStyleResolver as _;
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::spinner::Spinner;
use gpui_component::{
    ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, v_virtual_list,
};
use wisp_core::body::{BodyHandle, BodyId, BodyStore};

use crate::pager::{RAW_DISPLAY_CAP, Utf8Decoder, page};
use crate::pretty::syntax::{Language, TokenKind, for_kind};
use crate::pretty::{ContentKind, content_kind, pretty_json};
use crate::tab::{BodyView, Phase, RequestTab, TabEvent};
use crate::ui::response::{error_text, error_words};
use crate::ui::style::{SPACE_2, SPACE_3};
use crate::workspace::{Workspace, WorkspaceEvent};

const LINE_HEIGHT: f32 = 18.0;
/// Size of the monospace text; the char width that wrapping uses is measured at it.
const MONO_SIZE: Pixels = px(13.0);
/// Bodies over this are coloured off the UI thread.
const SYNC_COLOUR_LIMIT: usize = 64 * 1024;
/// Columns a tab takes when counting a line's width.
const TAB_COLS: usize = 4;
/// Longer lines are split so one element never holds megabytes of text.
const MAX_LINE: usize = 2000;
/// Load the next page when the visible range is this close to the end.
const PREFETCH_LINES: usize = 200;
const SNIFF: usize = 1024;

/// Pretty is offered only for JSON within the configured limit.
pub fn pretty_allowed(kind: Option<ContentKind>, size: u64, limit: u64) -> bool {
    kind == Some(ContentKind::Json) && size <= limit
}

/// Whether Pretty is the view on screen.
fn pretty_on_screen(view: BodyView, pretty_ok: bool, pretty: &Pretty) -> bool {
    view == BodyView::Pretty && pretty_ok && !matches!(pretty, Pretty::Failed(_))
}

/// Raw pages are prefetched whenever Raw is on screen and the visible range
/// is near the end of what is loaded, regardless of the Pretty state.
fn should_prefetch(
    has_body: bool,
    view: BodyView,
    pretty_ok: bool,
    pretty: &Pretty,
    range_end: usize,
    lines_len: usize,
) -> bool {
    has_body
        && !pretty_on_screen(view, pretty_ok, pretty)
        && range_end + PREFETCH_LINES >= lines_len
}

/// A jump requested from the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Jump {
    Top,
    End,
}

/// Maps a key press on the body list to a jump. End and Cmd/Ctrl+Down go to
/// the end, Home and Cmd/Ctrl+Up to the top (End and Home with any modifier);
/// anything else is not ours.
fn jump_for_key(key: &str, platform: bool) -> Option<Jump> {
    match (key, platform) {
        ("end", _) | ("down", true) => Some(Jump::End),
        ("home", _) | ("up", true) => Some(Jump::Top),
        _ => None,
    }
}

/// Whether a Raw or Pretty line list is on screen (not the placeholder,
/// the spinner or the binary notice), so the jump keys have something to move.
fn list_on_screen(has_body: bool, kind: Option<ContentKind>, pretty_working_shown: bool) -> bool {
    has_body && kind.is_some_and(|k| k != ContentKind::Binary) && !pretty_working_shown
}

/// Index of the last item of the list on screen: the Pretty lines when
/// Pretty is shown, else the raw lines plus the note and spare rows.
fn last_index(pretty_len: Option<usize>, raw_lines: usize) -> usize {
    pretty_len.map_or(raw_lines + 1, |n| n.saturating_sub(1))
}

/// A pending jump belongs to the view it started in; switching views drops it.
fn jump_still_valid(started_in_pretty: bool, pretty_now: bool) -> bool {
    started_in_pretty == pretty_now
}

/// What to do next for a pending jump to the end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum JumpStep {
    Nothing,
    LoadMore,
    Wait,
    /// Scroll to the bottom and clear the pending flag.
    ScrollToEnd,
}

fn jump_step(
    pending: bool,
    pretty_shown: bool,
    loading: bool,
    done: bool,
    capped: bool,
) -> JumpStep {
    if !pending {
        JumpStep::Nothing
    } else if pretty_shown || done || capped {
        JumpStep::ScrollToEnd
    } else if loading {
        JumpStep::Wait
    } else {
        JumpStep::LoadMore
    }
}

/// Display lines of a body. A line longer than `MAX_LINE` is stored as several
/// chunks; every chunk after the first is a continuation of the previous one.
#[derive(Clone, Debug, Default)]
pub struct Lines {
    text: Vec<SharedString>,
    cont: Vec<bool>,
    num: Vec<usize>,
    /// The last chunk came from a line that has not ended yet.
    open: bool,
}

impl Lines {
    fn len(&self) -> usize {
        self.text.len()
    }

    fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    fn get(&self, i: usize) -> Option<&SharedString> {
        self.text.get(i)
    }

    /// Whether chunk `i` continues the previous one rather than starting a source line.
    fn is_cont(&self, i: usize) -> bool {
        self.cont.get(i).copied().unwrap_or(false)
    }

    fn push_chunk(&mut self, chunk: &str, cont: bool) {
        let n = self.source_count() + usize::from(!cont);
        self.text.push(chunk.to_string().into());
        self.cont.push(cont);
        self.num.push(n);
    }

    /// The source line number of chunk `i`, 1-based.
    fn number(&self, i: usize) -> usize {
        self.num.get(i).copied().unwrap_or(0)
    }

    /// How many source lines there are.
    fn source_count(&self) -> usize {
        self.num.last().copied().unwrap_or(0)
    }
}

/// Appends `text` to `lines`, carrying an unterminated tail in `partial`.
pub fn push_text(lines: &mut Lines, partial: &mut String, text: &str) {
    partial.push_str(text);
    while let Some(i) = partial.find('\n') {
        push_line(lines, partial[..i].trim_end_matches('\r'));
        partial.drain(..=i);
    }
    while partial.len() > MAX_LINE {
        let cut = chunk_end(partial);
        let cont = lines.open;
        lines.push_chunk(&partial[..cut], cont);
        lines.open = true;
        partial.drain(..cut);
    }
}

/// Appends the end of a line; it continues the open line when there is one.
fn push_line(lines: &mut Lines, mut line: &str) {
    let mut cont = lines.open;
    lines.open = false;
    while line.len() > MAX_LINE {
        let cut = chunk_end(line);
        lines.push_chunk(&line[..cut], cont);
        cont = true;
        line = &line[cut..];
    }
    if cont && line.is_empty() {
        return;
    }
    lines.push_chunk(line, cont);
}

fn chunk_end(s: &str) -> usize {
    let mut cut = MAX_LINE;
    while !s.is_char_boundary(cut) {
        cut -= 1;
    }
    cut
}

fn split_lines(text: &str) -> Lines {
    let mut lines = Lines::default();
    let mut partial = String::new();
    push_text(&mut lines, &mut partial, text);
    if !partial.is_empty() {
        push_line(&mut lines, &partial);
    }
    lines
}

/// Colour spans of every line, offsets local to the line.
type LineSpan = (Range<usize>, TokenKind);
type LineSpans = Vec<Vec<LineSpan>>;

/// Colouring is on only for a kind with a tokenizer, within the display cap and `pretty_limit`.
fn colour_allowed(kind: Option<ContentKind>, len: u64, limit: u64, cap: u64) -> bool {
    kind.and_then(for_kind).is_some() && len <= limit && len <= cap
}

/// Splits spans over the text (the lines joined as `join_lines` does) into per-line spans.
fn per_line_spans(lines: &Lines, spans: &[(Range<usize>, TokenKind)]) -> LineSpans {
    let mut starts = Vec::with_capacity(lines.len());
    let mut at = 0;
    for (i, l) in lines.text.iter().enumerate() {
        if i > 0 && !lines.is_cont(i) {
            at += 1;
        }
        starts.push(at);
        at += l.len();
    }
    let mut out: LineSpans = vec![Vec::new(); lines.len()];
    for (r, kind) in spans {
        let mut start = r.start;
        let mut li = starts.partition_point(|&x| x <= start).saturating_sub(1);
        while start < r.end && li < lines.len() {
            let line_end = starts[li] + lines.text[li].len();
            let end = r.end.min(line_end);
            if end > start {
                out[li].push((start - starts[li]..end - starts[li], *kind));
            }
            li += 1;
            start = starts.get(li).copied().unwrap_or(usize::MAX);
        }
    }
    out
}

fn colour_with(lang: &dyn Language, lines: &Lines) -> LineSpans {
    let text = join_lines(lines);
    per_line_spans(lines, &lang.spans(&text))
}

fn colour_lines(kind: Option<ContentKind>, lines: &Lines) -> Option<LineSpans> {
    Some(colour_with(for_kind(kind?)?, lines))
}

/// The lines as source text: a newline before each source line, none before a continuation.
fn join_lines(lines: &Lines) -> String {
    let mut out = String::with_capacity(lines.text.iter().map(|l| l.len() + 1).sum());
    for (i, l) in lines.text.iter().enumerate() {
        if i > 0 && !lines.is_cont(i) {
            out.push('\n');
        }
        out.push_str(l);
    }
    out
}

/// One colouring pass at a time per view; a result for an older pass is dropped.
#[derive(Default)]
struct Colour {
    pass: u64,
    started: bool,
    spans: Option<LineSpans>,
}

impl Colour {
    /// Forgets everything and invalidates any pass still running.
    fn reset(&mut self) {
        self.pass += 1;
        self.started = false;
        self.spans = None;
    }

    fn begin(&mut self) -> u64 {
        self.started = true;
        self.pass
    }

    /// Stores `spans` when `pass` is still the current pass.
    fn accept(&mut self, pass: u64, spans: Option<LineSpans>) -> bool {
        if self.started && pass == self.pass {
            self.spans = spans;
            true
        } else {
            false
        }
    }

    fn line(&self, i: usize) -> &[(Range<usize>, TokenKind)] {
        self.spans
            .as_ref()
            .and_then(|s| s.get(i))
            .map_or(&[], Vec::as_slice)
    }
}

/// Chars that take two cells: East Asian Wide and Fullwidth plus Emoji_Presentation
/// (Unicode 16), sorted and non-overlapping.
const WIDE: &[(u32, u32)] = &[
    (0x1100, 0x115F),
    (0x17A4, 0x17A4),
    (0x231A, 0x231B),
    (0x2329, 0x232A),
    (0x23E9, 0x23EC),
    (0x23F0, 0x23F0),
    (0x23F3, 0x23F3),
    (0x25FD, 0x25FE),
    (0x2614, 0x2615),
    (0x2630, 0x2637),
    (0x2648, 0x2653),
    (0x267F, 0x267F),
    (0x268A, 0x268F),
    (0x2693, 0x2693),
    (0x26A1, 0x26A1),
    (0x26AA, 0x26AB),
    (0x26BD, 0x26BE),
    (0x26C4, 0x26C5),
    (0x26CE, 0x26CE),
    (0x26D4, 0x26D4),
    (0x26EA, 0x26EA),
    (0x26F2, 0x26F3),
    (0x26F5, 0x26F5),
    (0x26FA, 0x26FA),
    (0x26FD, 0x26FD),
    (0x2705, 0x2705),
    (0x270A, 0x270B),
    (0x2728, 0x2728),
    (0x274C, 0x274C),
    (0x274E, 0x274E),
    (0x2753, 0x2755),
    (0x2757, 0x2757),
    (0x2795, 0x2797),
    (0x27B0, 0x27B0),
    (0x27BF, 0x27BF),
    (0x2B1B, 0x2B1C),
    (0x2B50, 0x2B50),
    (0x2B55, 0x2B55),
    (0x2E80, 0x2E99),
    (0x2E9B, 0x2EF3),
    (0x2F00, 0x2FD5),
    (0x2FF0, 0x3029),
    (0x3030, 0x303E),
    (0x3041, 0x3096),
    (0x309B, 0x30FF),
    (0x3105, 0x312F),
    (0x3131, 0x3163),
    (0x3165, 0x318E),
    (0x3190, 0x31E5),
    (0x31EF, 0x321E),
    (0x3220, 0x3247),
    (0x3250, 0xA48C),
    (0xA490, 0xA4C6),
    (0xA960, 0xA97C),
    (0xAC00, 0xD7A3),
    (0xF900, 0xFAFF),
    (0xFE10, 0xFE19),
    (0xFE30, 0xFE52),
    (0xFE54, 0xFE66),
    (0xFE68, 0xFE6B),
    (0xFF01, 0xFF60),
    (0xFFE0, 0xFFE6),
    (0x16FE0, 0x16FE3),
    (0x16FF2, 0x16FF6),
    (0x17000, 0x18CDA),
    (0x18CFF, 0x18D20),
    (0x18D80, 0x18DF2),
    (0x18E00, 0x19191),
    (0x191A0, 0x191D2),
    (0x1AFF0, 0x1AFF3),
    (0x1AFF5, 0x1AFFB),
    (0x1AFFD, 0x1AFFE),
    (0x1B000, 0x1B128),
    (0x1B132, 0x1B132),
    (0x1B150, 0x1B152),
    (0x1B155, 0x1B155),
    (0x1B164, 0x1B168),
    (0x1B170, 0x1B2FB),
    (0x1D300, 0x1D356),
    (0x1D360, 0x1D376),
    (0x1F004, 0x1F004),
    (0x1F0CF, 0x1F0CF),
    (0x1F18E, 0x1F18E),
    (0x1F191, 0x1F19A),
    (0x1F1AE, 0x1F1AE),
    (0x1F200, 0x1F202),
    (0x1F210, 0x1F23B),
    (0x1F240, 0x1F248),
    (0x1F250, 0x1F251),
    (0x1F260, 0x1F265),
    (0x1F300, 0x1F320),
    (0x1F32D, 0x1F335),
    (0x1F337, 0x1F37C),
    (0x1F37E, 0x1F393),
    (0x1F3A0, 0x1F3CA),
    (0x1F3CF, 0x1F3D3),
    (0x1F3E0, 0x1F3F0),
    (0x1F3F4, 0x1F3F4),
    (0x1F3F8, 0x1F43E),
    (0x1F440, 0x1F440),
    (0x1F442, 0x1F4FC),
    (0x1F4FF, 0x1F53D),
    (0x1F54B, 0x1F54E),
    (0x1F550, 0x1F567),
    (0x1F57A, 0x1F57A),
    (0x1F595, 0x1F596),
    (0x1F5A4, 0x1F5A4),
    (0x1F5FB, 0x1F64F),
    (0x1F680, 0x1F6C5),
    (0x1F6CC, 0x1F6CC),
    (0x1F6D0, 0x1F6D2),
    (0x1F6D5, 0x1F6D9),
    (0x1F6DC, 0x1F6DF),
    (0x1F6EB, 0x1F6EC),
    (0x1F6F4, 0x1F6FC),
    (0x1F7DA, 0x1F7DA),
    (0x1F7E0, 0x1F7EB),
    (0x1F7F0, 0x1F7F0),
    (0x1F90C, 0x1F93A),
    (0x1F93C, 0x1F945),
    (0x1F947, 0x1F9FF),
    (0x1FA70, 0x1FA7C),
    (0x1FA80, 0x1FAC6),
    (0x1FAC8, 0x1FAC8),
    (0x1FACC, 0x1FADD),
    (0x1FADF, 0x1FAEB),
    (0x1FAEF, 0x1FAFA),
    (0x20000, 0x2FFFD),
    (0x30000, 0x3FFFD),
];

/// Terminal cells a char takes; East Asian wide and emoji count two.
fn cell_width(c: char) -> usize {
    match c {
        '\t' => TAB_COLS,
        c if c.is_control() => 1,
        c => {
            let c = c as u32;
            let wide = WIDE
                .binary_search_by(|&(lo, hi)| {
                    if hi < c {
                        std::cmp::Ordering::Less
                    } else if lo > c {
                        std::cmp::Ordering::Greater
                    } else {
                        std::cmp::Ordering::Equal
                    }
                })
                .is_ok();
            1 + usize::from(wide)
        }
    }
}

/// Byte ranges of the display rows of `line` at `cols` columns: always at least one,
/// each on char boundaries. A char wider than the panel gets a row to itself.
fn wrap_ranges(line: &str, cols: usize) -> Vec<Range<usize>> {
    let cols = cols.max(1);
    let mut out = Vec::new();
    let (mut start, mut used) = (0, 0);
    for (i, c) in line.char_indices() {
        let w = cell_width(c);
        if used + w > cols && i > start {
            out.push(start..i);
            start = i;
            used = 0;
        }
        used += w;
    }
    out.push(start..line.len());
    out
}

/// `wrap_ranges(..).len()` without building the ranges.
fn row_count(line: &str, cols: usize) -> usize {
    let cols = cols.max(1);
    let (mut rows, mut used) = (1, 0);
    for c in line.chars() {
        let w = cell_width(c);
        if used + w > cols && used > 0 {
            rows += 1;
            used = 0;
        }
        used += w;
    }
    rows
}

/// What the gutter shows on display row `row` of source line `number`:
/// the number on the first row only.
fn gutter_label(number: usize, row: usize) -> Option<usize> {
    (row == 0).then_some(number)
}

/// Columns that fit a text area `text_width` wide.
fn columns_for(text_width: Pixels, ch: Pixels) -> usize {
    if ch <= px(0.) {
        return 1;
    }
    (text_width / ch).max(1.0).floor() as usize
}

/// The part of `spans` inside `chunk`, offsets relative to the chunk.
fn chunk_runs(
    spans: &[(Range<usize>, TokenKind)],
    chunk: &Range<usize>,
) -> Vec<(Range<usize>, TokenKind)> {
    let first = spans.partition_point(|(r, _)| r.end <= chunk.start);
    spans[first..]
        .iter()
        .take_while(|(r, _)| r.start < chunk.end)
        .map(|(r, k)| {
            (
                r.start.max(chunk.start) - chunk.start..r.end.min(chunk.end) - chunk.start,
                *k,
            )
        })
        .collect()
}

enum Pretty {
    Idle,
    Working,
    Ready(Lines),
    Failed(String),
}

#[derive(Default)]
struct Raw {
    lines: Lines,
    partial: String,
    decoder: Utf8Decoder,
    next_page: u64,
    loading: bool,
    done: bool,
    capped: bool,
    error: Option<String>,
}

pub struct BodyPane {
    workspace: Entity<Workspace>,
    tab: Entity<RequestTab>,
    body: Option<BodyHandle>,
    kind: Option<ContentKind>,
    probing: bool,
    pretty: Pretty,
    raw: Raw,
    pretty_colour: Colour,
    raw_colour: Colour,
    /// Width of the list area as last painted, zero until the first paint.
    width: Pixels,
    cols: usize,
    /// What `sizes` was computed for: view, item count and columns.
    sizes_key: Option<(&'static str, usize, usize)>,
    sizes: Rc<Vec<Size<gpui::Pixels>>>,
    scroll: gpui_component::VirtualListScrollHandle,
    focus: FocusHandle,
    pending_jump_end: bool,
    /// Whether Pretty was on screen when the pending jump started.
    jump_in_pretty: bool,
    _sub: Subscription,
}

impl BodyPane {
    pub fn new(
        workspace: Entity<Workspace>,
        tab: Entity<RequestTab>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let sub = cx.subscribe(&tab, |this, _, event: &TabEvent, cx| {
            if *event == TabEvent::ResponseChanged {
                this.sync(cx);
            }
        });
        let mut this = Self {
            workspace,
            tab,
            body: None,
            kind: None,
            probing: false,
            pretty: Pretty::Idle,
            raw: Raw::default(),
            pretty_colour: Colour::default(),
            raw_colour: Colour::default(),
            width: px(0.),
            cols: 80,
            sizes_key: None,
            sizes: Rc::new(Vec::new()),
            scroll: gpui_component::VirtualListScrollHandle::new(),
            focus,
            pending_jump_end: false,
            jump_in_pretty: false,
            _sub: sub,
        };
        this.sync(cx);
        this
    }

    fn store(&self, cx: &Context<Self>) -> BodyStore {
        self.workspace.read(cx).bodies()
    }

    /// Drops all held text when the response carries a different body.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let handle = self.tab.read(cx).response.body;
        if handle.map(|h| h.id) != self.body.map(|h| h.id) {
            self.body = handle;
            self.kind = None;
            self.probing = false;
            self.pretty = Pretty::Idle;
            self.raw = Raw::default();
            self.pretty_colour.reset();
            self.raw_colour.reset();
            self.pending_jump_end = false;
            self.sizes_key = None;
            self.sizes = Rc::new(Vec::new());
        }
        cx.notify();
    }

    fn is_current(&self, id: BodyId) -> bool {
        self.body.map(|h| h.id) == Some(id)
    }

    fn pretty_ok(&self, cx: &Context<Self>) -> bool {
        let limit = self.workspace.read(cx).settings.pretty_limit;
        let size = self.body.map_or(0, |h| h.len);
        pretty_allowed(self.kind, size, limit)
    }

    fn showing_pretty(&self, cx: &Context<Self>) -> bool {
        pretty_on_screen(
            self.tab.read(cx).body_view,
            self.pretty_ok(cx),
            &self.pretty,
        )
    }

    /// Starts whatever background work the current view needs. Idempotent.
    fn ensure(&mut self, cx: &mut Context<Self>) {
        let Some(handle) = self.body else { return };
        if self.kind.is_none() {
            if !self.probing {
                self.probing = true;
                self.probe(handle, cx);
            }
            return;
        }
        if self.kind == Some(ContentKind::Binary) {
            return;
        }
        if self.showing_pretty(cx) {
            if matches!(self.pretty, Pretty::Idle) {
                self.start_pretty(handle, cx);
            }
        } else {
            if self.raw.lines.is_empty() && self.raw.partial.is_empty() {
                self.load_more(cx);
            } else if self.colour_on(handle, cx) {
                // Colouring needs the whole body, so load it without waiting for a scroll.
                self.load_more(cx);
            }
            self.maybe_colour_raw(handle, cx);
        }
    }

    /// Whether this body is coloured: it has a tokenizer and is within the cap and limit.
    fn colour_on(&self, handle: BodyHandle, cx: &Context<Self>) -> bool {
        let limit = self.workspace.read(cx).settings.pretty_limit;
        colour_allowed(self.kind, handle.len, limit, RAW_DISPLAY_CAP)
    }

    /// Colours the raw lines once they are all loaded, within the cap and limit.
    fn maybe_colour_raw(&mut self, handle: BodyHandle, cx: &mut Context<Self>) {
        if !self.raw.done || self.raw.capped || self.raw_colour.started {
            return;
        }
        if !self.colour_on(handle, cx) {
            return;
        }
        let Some(lang) = self.kind.and_then(for_kind) else {
            return;
        };
        let pass = self.raw_colour.begin();
        let lines = self.raw.lines.clone();
        let total: usize = lines.text.iter().map(|l| l.len() + 1).sum();
        if total <= SYNC_COLOUR_LIMIT {
            let spans = colour_with(lang, &lines);
            self.raw_colour.accept(pass, Some(spans));
            return;
        }
        cx.spawn(async move |this, cx| {
            let spans = cx
                .background_executor()
                .spawn(async move { colour_with(lang, &lines) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.is_current(handle.id) && this.raw_colour.accept(pass, Some(spans)) {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn probe(&self, handle: BodyHandle, cx: &mut Context<Self>) {
        let store = self.store(cx);
        let headers = self.tab.read(cx).response.headers.clone();
        cx.spawn(async move |this, cx| {
            let kind = cx
                .background_executor()
                .spawn(async move {
                    let sniff = store.read(&handle, 0, SNIFF).unwrap_or_default();
                    content_kind(&headers, &sniff)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.is_current(handle.id) {
                    this.kind = Some(kind);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn start_pretty(&mut self, handle: BodyHandle, cx: &mut Context<Self>) {
        self.pretty = Pretty::Working;
        let pass = self.pretty_colour.begin();
        let kind = self.kind;
        let limit = self.workspace.read(cx).settings.pretty_limit;
        let store = self.store(cx);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut bytes = Vec::with_capacity(handle.len as usize);
                    let mut index = 0;
                    while let Some(p) = page(handle.len, index) {
                        let chunk = store
                            .read(&handle, p.offset, p.len)
                            .map_err(|e| e.to_string())?;
                        bytes.extend_from_slice(&chunk);
                        index += 1;
                    }
                    pretty_json(&bytes)
                        .map(|s| {
                            let lines = split_lines(&s);
                            // The pretty text is coloured only within the cap and limit too.
                            let len = handle.len.max(s.len() as u64);
                            let spans = if colour_allowed(kind, len, limit, RAW_DISPLAY_CAP) {
                                colour_lines(kind, &lines)
                            } else {
                                None
                            };
                            (lines, spans)
                        })
                        .map_err(|e| format!("{} (at byte {})", e.message, e.offset))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.is_current(handle.id) {
                    this.pretty = match result {
                        Ok((lines, spans)) => {
                            this.pretty_colour.accept(pass, spans);
                            Pretty::Ready(lines)
                        }
                        Err(e) => Pretty::Failed(e),
                    };
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Reads the next page of the raw view on the background executor.
    fn load_more(&mut self, cx: &mut Context<Self>) {
        let Some(handle) = self.body else { return };
        if self.raw.loading || self.raw.done {
            return;
        }
        let Some(p) = page(handle.len, self.raw.next_page) else {
            self.finish_raw();
            cx.notify();
            return;
        };
        if p.offset >= RAW_DISPLAY_CAP {
            self.raw.capped = true;
            self.finish_raw();
            cx.notify();
            return;
        }
        self.raw.loading = true;
        let store = self.store(cx);
        cx.spawn(async move |this, cx| {
            let bytes = cx
                .background_executor()
                .spawn(async move { store.read(&handle, p.offset, p.len) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if !this.is_current(handle.id) {
                    return;
                }
                this.raw.loading = false;
                match bytes {
                    Ok(bytes) => {
                        let text = this.raw.decoder.push(&bytes);
                        let raw = &mut this.raw;
                        push_text(&mut raw.lines, &mut raw.partial, &text);
                        raw.next_page += 1;
                    }
                    Err(e) => {
                        this.raw.error = Some(e.to_string());
                        this.raw.done = true;
                    }
                }
                this.advance_jump(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn pretty_working_shown(&self, cx: &Context<Self>) -> bool {
        matches!(self.pretty, Pretty::Working) && self.showing_pretty(cx)
    }

    fn on_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        if !list_on_screen(
            self.body.is_some(),
            self.kind,
            self.pretty_working_shown(cx),
        ) {
            return;
        }
        match jump_for_key(&k.key, k.modifiers.platform || k.modifiers.control) {
            Some(Jump::End) => {
                self.pending_jump_end = true;
                self.jump_in_pretty = self.showing_pretty(cx);
                self.advance_jump(cx);
            }
            Some(Jump::Top) => {
                self.pending_jump_end = false;
                self.scroll.scroll_to_item(0, ScrollStrategy::Top);
            }
            None => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Takes the next step of a pending jump to the end.
    fn advance_jump(&mut self, cx: &mut Context<Self>) {
        if !jump_still_valid(self.jump_in_pretty, self.showing_pretty(cx)) {
            self.pending_jump_end = false;
            return;
        }
        let step = jump_step(
            self.pending_jump_end,
            self.showing_pretty(cx),
            self.raw.loading,
            self.raw.done,
            self.raw.capped,
        );
        match step {
            JumpStep::Nothing | JumpStep::Wait => {}
            JumpStep::LoadMore => {
                self.load_more(cx);
                // load_more may finish at once without a page landing.
                if self.raw.done || self.raw.capped {
                    self.advance_jump(cx);
                }
            }
            JumpStep::ScrollToEnd => {
                self.pending_jump_end = false;
                let pretty_len = match &self.pretty {
                    Pretty::Ready(l) if self.showing_pretty(cx) => Some(l.len()),
                    _ => None,
                };
                let last = last_index(pretty_len, self.raw.lines.len());
                self.scroll.scroll_to_item(last, ScrollStrategy::Top);
            }
        }
    }

    fn finish_raw(&mut self) {
        let tail = self.raw.decoder.finish();
        let raw = &mut self.raw;
        let mut partial = std::mem::take(&mut raw.partial);
        partial.push_str(&tail);
        if !partial.is_empty() {
            push_line(&mut raw.lines, &partial);
        }
        raw.done = true;
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        let Some(handle) = self.body else { return };
        let store = self.store(cx);
        let workspace = self.workspace.clone();
        let dir = std::env::var_os("HOME").map_or_else(|| PathBuf::from("."), PathBuf::from);
        let name = match self.kind {
            Some(ContentKind::Json) => "response.json",
            Some(ContentKind::Xml) => "response.xml",
            Some(ContentKind::Html) => "response.html",
            Some(ContentKind::Text) => "response.txt",
            _ => "response.bin",
        };
        let rx = cx.prompt_for_new_path(&dir, Some(name));
        cx.spawn(async move |_, cx| {
            let notice = match rx.await {
                Ok(Ok(Some(path))) => {
                    let shown = path.display().to_string();
                    let result = cx
                        .background_executor()
                        .spawn(async move { write_body(&store, &handle, &path) })
                        .await;
                    match result {
                        Ok(()) => format!("Saved {shown}"),
                        Err(e) => format!("Save failed: {e}"),
                    }
                }
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(e)) => format!("Save failed: {e}"),
            };
            workspace.update(cx, |_, cx| {
                cx.emit(WorkspaceEvent::Notice(notice.into()));
            });
        })
        .detach();
    }

    /// Records the list area's width; a change re-wraps the rows.
    fn set_width(&mut self, width: Pixels, cx: &mut Context<Self>) {
        if (width - self.width).abs() > px(0.5) {
            self.width = width;
            cx.notify();
        }
    }

    /// The text of item `i` of the view on screen, with its line number when it is a body line.
    fn item(&self, pretty: bool, i: usize) -> (Option<SharedString>, &[LineSpan], Option<usize>) {
        if pretty {
            if let Pretty::Ready(lines) = &self.pretty {
                return (
                    lines.get(i).cloned(),
                    self.pretty_colour.line(i),
                    (i < lines.len() && !lines.is_cont(i)).then(|| lines.number(i)),
                );
            }
            return (None, &[], None);
        }
        let lines = &self.raw.lines;
        (
            self.raw_item(i),
            self.raw_colour.line(i),
            (i < lines.len() && !lines.is_cont(i)).then(|| lines.number(i)),
        )
    }

    fn lines_view(
        &mut self,
        id: &'static str,
        count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let mono = cx.theme().mono_font_family.clone();
        let text_system = window.text_system();
        let ch = text_system
            .ch_width(
                text_system.resolve_font(&gpui::font(mono.clone())),
                MONO_SIZE,
            )
            .unwrap_or(px(8.));
        let numbered = match &self.pretty {
            Pretty::Ready(l) if id == "pretty-lines" => l.source_count(),
            _ if id == "pretty-lines" => count,
            _ => self.raw.lines.source_count(),
        };
        let digits = numbered.max(1).to_string().len().max(2);
        let gutter = ch * digits as f32 + SPACE_2;
        let width = if self.width > px(0.) {
            self.width
        } else {
            window.viewport_size().width
        };
        // Row padding on both sides, the gutter and room for the scrollbar.
        let text_width = width - gutter - SPACE_2 * 2.0 - SPACE_3;
        let cols = columns_for(text_width, ch);
        self.cols = cols;
        let pretty = id == "pretty-lines";
        if self.sizes_key != Some((id, count, cols)) {
            let sizes = (0..count)
                .map(|i| {
                    let rows = match self.item(pretty, i).0 {
                        Some(t) => row_count(&t, cols),
                        None => 1,
                    };
                    size(px(1.), px(LINE_HEIGHT * rows as f32))
                })
                .collect();
            self.sizes = Rc::new(sizes);
            self.sizes_key = Some((id, count, cols));
        }
        let sizes = self.sizes.clone();
        let list = v_virtual_list(cx.entity(), id, sizes, move |this, range, _window, cx| {
            if should_prefetch(
                this.body.is_some(),
                this.tab.read(cx).body_view,
                this.pretty_ok(cx),
                &this.pretty,
                range.end,
                this.raw.lines.len(),
            ) {
                this.load_more(cx);
            }
            let mono = cx.theme().mono_font_family.clone();
            let muted = cx.theme().muted_foreground;
            let syntax = cx.theme().highlight_theme.clone();
            let cols = this.cols;
            let pretty = this.showing_pretty(cx);
            range
                .map(|i| {
                    let (text, spans, number) = this.item(pretty, i);
                    // A continuation chunk has no number; a note row is dimmed.
                    let is_note = i >= this.item_chunks(pretty);
                    let text = text.unwrap_or_default();
                    let chunks = wrap_ranges(&text, cols);
                    let rows = chunks.len();
                    let body = chunks.into_iter().map(|chunk| {
                        let piece = text[chunk.clone()].to_string();
                        let runs: Vec<_> = chunk_runs(spans, &chunk)
                            .into_iter()
                            .filter_map(|(r, k)| {
                                let style = syntax.style(k.theme_name()?)?;
                                Some((r, style))
                            })
                            .collect();
                        let row = div().h(px(LINE_HEIGHT)).whitespace_nowrap();
                        if runs.is_empty() {
                            row.child(piece)
                        } else {
                            row.child(StyledText::new(piece).with_highlights(runs))
                        }
                    });
                    let label = number
                        .and_then(|n| gutter_label(n, 0))
                        .map(|n| n.to_string());
                    div()
                        .flex()
                        .h(px(LINE_HEIGHT * rows as f32))
                        .px(SPACE_2)
                        .font_family(mono.clone())
                        .text_size(MONO_SIZE)
                        .line_height(px(LINE_HEIGHT))
                        .when_note(is_note, muted)
                        .child(
                            div()
                                .flex_none()
                                .w(gutter)
                                .pr(SPACE_2)
                                .text_right()
                                .text_color(muted)
                                .children(label),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .flex()
                                .flex_col()
                                .children(body),
                        )
                })
                .collect::<Vec<_>>()
        })
        .track_scroll(&self.scroll);
        // The canvas reports the area's width so wrapping follows the window.
        let view = cx.entity();
        let probe = canvas(
            move |bounds, _, cx| {
                view.update(cx, |this, cx| this.set_width(bounds.size.width, cx));
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        // v_virtual_list has no scrollbar of its own, so the list sits in a
        // relative wrapper and the shared handle drives a vertical scrollbar
        // layer (ScrollableElement::vertical_scrollbar, as in scroll/scrollable.rs).
        div()
            .id(SharedString::from(format!("{id}-scroll")))
            .relative()
            .size_full()
            .child(probe)
            .child(list)
            .vertical_scrollbar(&self.scroll)
            .into_any_element()
    }

    /// Copies the body as shown: the Pretty text when that is on screen, else the
    /// body's own bytes read from the store up to the display cap.
    pub fn copy_displayed(&self, cx: &mut Context<Self>) {
        if let Pretty::Ready(lines) = &self.pretty
            && self.showing_pretty(cx)
        {
            cx.write_to_clipboard(ClipboardItem::new_string(join_lines(lines)));
            return;
        }
        let Some(handle) = self.body else { return };
        if self.kind == Some(ContentKind::Binary) {
            return;
        }
        let store = self.store(cx);
        cx.spawn(async move |_, cx| {
            let text = cx
                .background_executor()
                .spawn(async move { read_text(&store, &handle, RAW_DISPLAY_CAP) })
                .await;
            if let Some(text) = text {
                cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string(text)));
            }
        })
        .detach();
    }

    /// How many chunks of body text the view on screen holds; items past it are notes.
    fn item_chunks(&self, pretty: bool) -> usize {
        match &self.pretty {
            Pretty::Ready(l) if pretty => l.len(),
            _ => self.raw.lines.len(),
        }
    }

    fn raw_item(&self, i: usize) -> Option<SharedString> {
        if let Some(l) = self.raw.lines.get(i) {
            return Some(l.clone());
        }
        if i == self.raw.lines.len() {
            if self.raw.capped {
                return Some("Showing the first 4 MB — Save to read the rest".into());
            }
            return self.raw.error.clone().map(Into::into);
        }
        None
    }
}

trait NoteStyle: Styled + Sized {
    fn when_note(self, note: bool, color: gpui::Hsla) -> Self {
        if note { self.text_color(color) } else { self }
    }
}
impl NoteStyle for gpui::Div {}

/// The body's text, at most `cap` bytes of it, or `None` when a page cannot be read.
fn read_text(store: &BodyStore, handle: &BodyHandle, cap: u64) -> Option<String> {
    let mut decoder = Utf8Decoder::default();
    let mut text = String::new();
    let mut index = 0;
    while let Some(p) = page(handle.len, index) {
        if p.offset >= cap {
            break;
        }
        let bytes = store.read(handle, p.offset, p.len).ok()?;
        text.push_str(&decoder.push(&bytes));
        index += 1;
    }
    text.push_str(&decoder.finish());
    Some(text)
}

fn write_body(
    store: &BodyStore,
    handle: &BodyHandle,
    path: &std::path::Path,
) -> Result<(), String> {
    // Only a file we created is ours to remove; a failed create leaves the target alone.
    let mut file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let result = write_pages(store, handle, &mut file);
    if result.is_err() {
        drop(file);
        let _ = std::fs::remove_file(path);
    }
    result
}

fn write_pages(
    store: &BodyStore,
    handle: &BodyHandle,
    file: &mut std::fs::File,
) -> Result<(), String> {
    let mut index = 0;
    while let Some(p) = page(handle.len, index) {
        let chunk = store
            .read(handle, p.offset, p.len)
            .map_err(|e| e.to_string())?;
        file.write_all(&chunk).map_err(|e| e.to_string())?;
        index += 1;
    }
    file.flush().map_err(|e| e.to_string())
}

impl Render for BodyPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure(cx);
        if self.tab.read(cx).response.phase == Phase::Failed {
            return self.error_panel(cx).into_any_element();
        }
        let size = self.body.map_or(0, |h| h.len);
        let view = self.tab.read(cx).body_view;
        let pretty_ok = self.pretty_ok(cx);
        let pretty_shown = self.showing_pretty(cx);
        let limit = self.workspace.read(cx).settings.pretty_limit;

        let tab = self.tab.clone();
        let tab2 = self.tab.clone();
        let pretty_btn = Button::new("view-pretty")
            .label("Pretty")
            .small()
            .ghost()
            .selected(pretty_shown)
            .disabled(!pretty_ok && self.kind.is_some())
            .on_click(move |_, _, cx| tab.update(cx, |t, cx| set_view(t, BodyView::Pretty, cx)));
        let pretty_btn = if !pretty_ok && self.kind.is_some() {
            let why = if self.kind == Some(ContentKind::Json) {
                format!(
                    "Body is over the pretty-print limit ({})",
                    crate::format::format_size(limit)
                )
            } else {
                "Pretty is only available for JSON".to_string()
            };
            pretty_btn.tooltip(why)
        } else {
            pretty_btn
        };
        let raw_btn = Button::new("view-raw")
            .label("Raw")
            .small()
            .ghost()
            .selected(!pretty_shown)
            .on_click(move |_, _, cx| tab2.update(cx, |t, cx| set_view(t, BodyView::Raw, cx)));
        let toolbar = div()
            .flex()
            .items_center()
            .gap_1()
            .p_1()
            .child(pretty_btn)
            .child(raw_btn)
            .child(div().flex_1());

        let mut root = div().flex().flex_col().size_full().child(toolbar);
        if let Pretty::Failed(e) = &self.pretty
            && view == BodyView::Pretty
        {
            root = root.child(
                div()
                    .px_2()
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(format!("Not valid JSON, showing raw: {e}")),
            );
        }

        let body = if self.body.is_none() {
            div().p_2().child("No body")
        } else if self.kind.is_none() || matches!(self.pretty, Pretty::Working) && pretty_shown {
            div().p_2().child(Spinner::new())
        } else if self.kind == Some(ContentKind::Binary) {
            div().p_2().child(format!("Binary body, {size} bytes"))
        } else if pretty_shown {
            let n = match &self.pretty {
                Pretty::Ready(l) => l.len(),
                _ => 0,
            };
            div()
                .flex_1()
                .child(self.lines_view("pretty-lines", n, window, cx))
        } else {
            let n = self.raw.lines.len() + 2;
            div()
                .flex_1()
                .child(self.lines_view("raw-lines", n, window, cx))
        };
        root.id("body-pane")
            .track_focus(&self.focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| window.focus(&this.focus, cx)),
            )
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| this.on_key(ev, cx)))
            .child(body.min_h_0())
            .into_any_element()
    }
}

impl BodyPane {
    /// The whole failure in place of the body: heading, wrapped scrollable message, Copy.
    fn error_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let err = self.tab.read(cx).response.error.clone();
        let text = error_text(err.as_ref());
        let words = err
            .as_ref()
            .map_or("Request failed", |e| error_words(e.kind));
        let message = err.map(|e| e.message).unwrap_or_default();
        let danger = cx.theme().danger;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .size_full()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().text_color(danger).child(words))
                    .child(
                        Button::new("copy-error")
                            .icon(IconName::Copy)
                            .label("Copy error")
                            .small()
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                            }),
                    ),
            )
            .child(
                div()
                    .id("error-message")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(div().w_full().child(message)),
            )
    }
}

fn set_view(t: &mut RequestTab, view: BodyView, cx: &mut Context<RequestTab>) {
    t.body_view = view;
    cx.emit(TabEvent::ResponseChanged);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cell_width_covers_wide_and_emoji() {
        for c in [
            '\u{4E2D}',
            '\u{FF21}',
            '\u{1F600}',
            '\u{1F680}',
            '\u{1FA70}',
            '\u{231A}',
            '\u{2705}',
            '\u{1F7E0}',
            '\u{1F6D5}',
        ] {
            assert_eq!(cell_width(c), 2, "{c:?}");
        }
        for c in ['a', 'é', '\u{2603}', '\u{FF61}'] {
            assert_eq!(cell_width(c), 1, "{c:?}");
        }
        assert!(WIDE.windows(2).all(|w| w[0].1 < w[1].0));
    }

    fn lines(v: &[&str]) -> Lines {
        let mut l = Lines::default();
        for s in v {
            push_line(&mut l, s);
        }
        l
    }

    #[test]
    fn the_cap_and_limit_disable_colouring() {
        let json = Some(ContentKind::Json);
        let (limit, cap) = (5 << 20, 4 << 20);
        assert!(colour_allowed(json, 1000, limit, cap));
        assert!(colour_allowed(json, cap, limit, cap));
        assert!(!colour_allowed(json, cap + 1, limit, cap));
        assert!(!colour_allowed(json, 2000, 1000, cap));
        assert!(!colour_allowed(Some(ContentKind::Text), 10, limit, cap));
        assert!(!colour_allowed(None, 10, limit, cap));
        assert!(colour_allowed(Some(ContentKind::Html), 10, limit, cap));
    }

    #[test]
    fn wrapped_rows_are_numbered_once() {
        let line = "x".repeat(25);
        let rows = wrap_ranges(&line, 10);
        assert_eq!(rows, vec![0..10, 10..20, 20..25]);
        assert_eq!(row_count(&line, 10), 3);
        let labels: Vec<_> = (0..rows.len()).map(|r| gutter_label(5, r)).collect();
        assert_eq!(labels, vec![Some(5), None, None]);
        assert_eq!(wrap_ranges("", 10), vec![0..0]);
        assert_eq!(row_count("", 10), 1);
        assert_eq!(row_count("0123456789", 10), 1);
    }

    #[test]
    fn wrapping_respects_char_boundaries_and_width() {
        let t = "añ→日本語x";
        for cols in 1..12 {
            let rows = wrap_ranges(t, cols);
            assert_eq!(rows.len(), row_count(t, cols), "cols {cols}");
            let mut at = 0;
            for r in &rows {
                assert_eq!(r.start, at);
                assert!(t.is_char_boundary(r.end));
                at = r.end;
            }
            assert_eq!(at, t.len());
        }
        // Each wide char takes two columns.
        assert_eq!(wrap_ranges("日本語", 4), vec![0..6, 6..9]);
    }

    #[test]
    fn columns_follow_the_width() {
        assert_eq!(columns_for(px(100.), px(10.)), 10);
        assert_eq!(columns_for(px(105.), px(10.)), 10);
        assert_eq!(columns_for(px(-5.), px(10.)), 1);
        assert_eq!(columns_for(px(100.), px(0.)), 1);
        // A narrower panel gives more rows for the same line.
        assert!(
            row_count(&"x".repeat(100), columns_for(px(200.), px(10.)))
                > row_count(&"x".repeat(100), columns_for(px(600.), px(10.)))
        );
    }

    #[test]
    fn a_stale_colour_result_is_dropped() {
        let mut c = Colour::default();
        let first = c.begin();
        c.reset();
        let second = c.begin();
        assert!(!c.accept(first, Some(vec![vec![]])));
        assert!(c.spans.is_none());
        assert!(c.accept(second, Some(vec![vec![]])));
        assert!(c.spans.is_some());
        // A pass that was never started accepts nothing.
        let mut idle = Colour::default();
        assert!(!idle.accept(0, Some(Vec::new())));
    }

    #[test]
    fn spans_split_across_lines() {
        let l = lines(&["{\"a\": \"x", "y\"}"]);
        let text = join_lines(&l);
        let spans = for_kind(ContentKind::Json).unwrap().spans(&text);
        let per = per_line_spans(&l, &spans);
        assert_eq!(per.len(), 2);
        assert!(
            per[0]
                .iter()
                .any(|(r, k)| *k == TokenKind::String && r.end == l.text[0].len())
        );
        assert!(
            per[1]
                .iter()
                .any(|(r, k)| *k == TokenKind::String && r.start == 0 && r.end == 2)
        );
    }

    #[test]
    fn chunk_runs_clip_to_the_chunk() {
        let spans = vec![(0..4, TokenKind::Tag), (6..12, TokenKind::String)];
        assert_eq!(
            chunk_runs(&spans, &(2..8)),
            vec![(0..2, TokenKind::Tag), (4..6, TokenKind::String)]
        );
        assert!(chunk_runs(&spans, &(4..6)).is_empty());
    }

    fn save_fixture() -> (BodyStore, BodyHandle, std::path::PathBuf) {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let store = BodyStore::new(1 << 20);
        let mut w = store.writer();
        w.write(b"hello body").unwrap();
        let handle = w.finish().unwrap();
        let dir = std::env::temp_dir().join(format!("wisp-save-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        (store, handle, dir)
    }

    #[cfg(unix)]
    #[test]
    fn failed_create_keeps_existing_target() {
        use std::os::unix::fs::PermissionsExt;
        let (store, handle, dir) = save_fixture();
        let target = dir.join("existing.txt");
        std::fs::write(&target, b"original").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o444)).unwrap();
        let denied = std::fs::OpenOptions::new()
            .write(true)
            .open(&target)
            .is_err();
        if denied {
            assert!(write_body(&store, &handle, &target).is_err());
            assert_eq!(std::fs::read(&target).unwrap(), b"original");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failure_after_create_removes_partial_file() {
        let (store, handle, dir) = save_fixture();
        let target = dir.join("out.bin");
        store.release(&handle);
        assert!(write_body(&store, &handle, &target).is_err());
        assert!(!target.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn successful_save_writes_body() {
        let (store, handle, dir) = save_fixture();
        let target = dir.join("ok.bin");
        write_body(&store, &handle, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"hello body");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pretty_only_for_small_json() {
        assert!(pretty_allowed(Some(ContentKind::Json), 10, 10));
        assert!(!pretty_allowed(Some(ContentKind::Json), 11, 10));
        assert!(!pretty_allowed(Some(ContentKind::Text), 1, 10));
        assert!(!pretty_allowed(None, 1, 10));
    }

    #[test]
    fn lines_split_across_pushes() {
        let mut lines = Lines::default();
        let mut partial = String::new();
        push_text(&mut lines, &mut partial, "a\r\nb");
        push_text(&mut lines, &mut partial, "c\n\nd");
        let got: Vec<&str> = lines.text.iter().map(|l| l.as_ref()).collect();
        assert_eq!(got, ["a", "bc", ""]);
        assert_eq!(partial, "d");
    }

    #[test]
    fn long_lines_are_chunked_on_char_boundaries() {
        let text = "é".repeat(MAX_LINE);
        let lines = split_lines(&text);
        assert!(lines.len() >= 2);
        assert!(lines.text.iter().all(|l| l.len() <= MAX_LINE));
        assert_eq!(lines.text.concat(), text);
    }

    #[test]
    fn continuation_chunks_are_not_numbered_and_join_without_a_separator() {
        let long = "x".repeat(MAX_LINE * 2 + 5);
        let text = format!("a\n{long}\nb");
        let lines = split_lines(&text);
        assert_eq!(lines.len(), 5);
        let numbers: Vec<_> = (0..lines.len())
            .map(|i| (!lines.is_cont(i)).then(|| lines.number(i)))
            .collect();
        assert_eq!(numbers, vec![Some(1), Some(2), None, None, Some(3)]);
        assert_eq!(lines.source_count(), 3);
        assert_eq!(join_lines(&lines), text);
    }

    #[test]
    fn a_line_split_across_pushes_stays_one_source_line() {
        let long = "y".repeat(MAX_LINE * 3);
        let mut lines = Lines::default();
        let mut partial = String::new();
        push_text(&mut lines, &mut partial, &long[..MAX_LINE * 2 + 10]);
        push_text(
            &mut lines,
            &mut partial,
            &format!("{}\nz\n", &long[MAX_LINE * 2 + 10..]),
        );
        assert_eq!(lines.source_count(), 2);
        assert_eq!(join_lines(&lines), format!("{long}\nz"));
    }

    #[test]
    fn spans_cross_continuation_chunks() {
        let text = format!("{{\"a\": \"{}\"}}", "x".repeat(MAX_LINE + 50));
        let l = split_lines(&text);
        let per = colour_lines(Some(ContentKind::Json), &l).unwrap();
        assert!(per[1].iter().any(|(_, k)| *k == TokenKind::String));
        assert!(per[0].iter().any(|(_, k)| *k == TokenKind::String));
    }

    #[test]
    fn page_size_is_a_divisor_of_the_cap() {
        use crate::pager::PAGE_SIZE;
        assert_eq!(RAW_DISPLAY_CAP % PAGE_SIZE as u64, 0);
    }

    #[test]
    fn a_pending_jump_loads_waits_or_scrolls_by_state() {
        // (a) pending, idle, not finished: load the next page.
        assert_eq!(
            jump_step(true, false, false, false, false),
            JumpStep::LoadMore
        );
        // (b) pending, a page in flight: wait.
        assert_eq!(jump_step(true, false, true, false, false), JumpStep::Wait);
        // (c) pending, done or capped: scroll to the end.
        assert_eq!(
            jump_step(true, false, false, true, false),
            JumpStep::ScrollToEnd
        );
        assert_eq!(
            jump_step(true, false, false, false, true),
            JumpStep::ScrollToEnd
        );
        // (d) Pretty on screen: scroll at once, no raw load.
        assert_eq!(
            jump_step(true, true, false, false, false),
            JumpStep::ScrollToEnd
        );
        assert_eq!(
            jump_step(true, true, true, false, false),
            JumpStep::ScrollToEnd
        );
        // (e) nothing pending: nothing.
        assert_eq!(
            jump_step(false, false, false, false, false),
            JumpStep::Nothing
        );
        assert_eq!(jump_step(false, true, false, true, true), JumpStep::Nothing);
    }

    #[test]
    fn list_gating_and_last_index_follow_the_view_on_screen() {
        let t = Some(ContentKind::Text);
        assert!(list_on_screen(true, t, false));
        assert!(!list_on_screen(false, t, false));
        assert!(!list_on_screen(true, None, false));
        assert!(!list_on_screen(true, Some(ContentKind::Binary), false));
        assert!(!list_on_screen(true, Some(ContentKind::Json), true));
        assert_eq!(last_index(None, 10), 11);
        assert_eq!(last_index(Some(5), 10), 4);
        assert_eq!(last_index(Some(0), 10), 0);
    }

    #[test]
    fn end_home_and_command_arrows_map_to_jumps() {
        assert_eq!(jump_for_key("end", false), Some(Jump::End));
        assert_eq!(jump_for_key("down", true), Some(Jump::End));
        assert_eq!(jump_for_key("home", false), Some(Jump::Top));
        assert_eq!(jump_for_key("up", true), Some(Jump::Top));
        assert_eq!(jump_for_key("end", true), Some(Jump::End));
        assert_eq!(jump_for_key("home", true), Some(Jump::Top));
        assert!(jump_still_valid(false, false));
        assert!(jump_still_valid(true, true));
        assert!(!jump_still_valid(false, true));
        assert!(!jump_still_valid(true, false));
        assert_eq!(jump_for_key("down", false), None);
        assert_eq!(jump_for_key("up", false), None);
        assert_eq!(jump_for_key("a", true), None);
    }

    #[test]
    fn raw_view_prefetches_even_when_pretty_is_ready() {
        let ready = Pretty::Ready(Lines::default());
        // Raw on screen, Pretty already Ready, near the end: must prefetch.
        assert!(should_prefetch(
            true,
            BodyView::Raw,
            true,
            &ready,
            990,
            1000
        ));
        // Pretty on screen: no raw prefetch.
        assert!(!should_prefetch(
            true,
            BodyView::Pretty,
            true,
            &ready,
            990,
            1000
        ));
        // Failed Pretty falls back to Raw, which must prefetch.
        let failed = Pretty::Failed(String::new());
        assert!(should_prefetch(
            true,
            BodyView::Pretty,
            true,
            &failed,
            990,
            1000
        ));
        // Far from the end, or no body: no prefetch.
        assert!(!should_prefetch(
            true,
            BodyView::Raw,
            true,
            &ready,
            10,
            1000
        ));
        assert!(!should_prefetch(
            false,
            BodyView::Raw,
            true,
            &ready,
            990,
            1000
        ));
    }
}
