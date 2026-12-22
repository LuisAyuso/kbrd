use std::cell::RefCell;
use std::time::Duration;

use dfui::taffy::{Dimension, LengthPercentageAuto, Position, Style};
use dfui::widgets::{Styled, column, container, row, stateful, text};
use dfui::anim::ease;
use dfui::{
    Animated, App, Color, Element, Event, EventCx, Handle, Instant, Layer, PaintCx, Rect, Role,
    Theme, Widget,
};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Lang {
    #[default]
    De,
    Es,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Shift {
    #[default]
    Off,
    Once,
    Lock,
}

/// What the keyboard sends to the app being typed into.
#[derive(Clone, PartialEq, Debug)]
pub enum Out {
    Text(String),
    Backspace,
    Enter,
}

#[derive(Default)]
pub struct State {
    pub lang: Lang,
    pub shift: Shift,
    pub symbols: bool,
    /// A dead accent waiting for the next letter.
    pub dead: Option<char>,
    pub pressed: Option<Press>,
}

/// The key under the finger, and its popup.
#[derive(Clone, Copy, Debug)]
pub struct Press {
    /// Row and column of the key.
    pub at: (usize, usize),
    pub since: Instant,
    pub x0: f32,
    /// Showing the alternatives, after a long press.
    pub long: bool,
    pub sel: usize,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Key {
    Char(char),
    Dead(char),
    Shift,
    Back,
    Enter,
    Space,
    Symbols,
}

const DE: [&str; 3] = ["qwertzuiopü", "asdfghjklöä", "yxcvbnmß"];
const ES: [&str; 3] = ["qwertyuiop", "asdfghjklñ", "zxcvbnm"];
const SYMBOLS: [&str; 3] = ["1234567890", "@#€%&-+()/", "¿?¡!\"':;*"];

fn accent(dead: char, c: char) -> Option<char> {
    let table: &[(char, char)] = match dead {
        '´' => &[('a', 'á'), ('e', 'é'), ('i', 'í'), ('o', 'ó'), ('u', 'ú')],
        '¨' => &[('u', 'ü')],
        _ => &[],
    };
    let lower = c.to_lowercase().next()?;
    let (_, a) = table.iter().find(|(b, _)| *b == lower)?;
    Some(if c.is_uppercase() { a.to_uppercase().next()? } else { *a })
}

fn shifted(c: char, shift: Shift) -> char {
    if shift == Shift::Off || c == 'ß' {
        c
    } else {
        c.to_uppercase().next().unwrap_or(c)
    }
}

/// Applies a key press to the state and returns what to send, if anything.
pub fn press(s: &mut State, k: Key) -> Option<Out> {
    let out = match k {
        Key::Char(c) => {
            let c = shifted(c, s.shift);
            if s.shift == Shift::Once {
                s.shift = Shift::Off;
            }
            let t = match s.dead.take() {
                Some(d) => accent(d, c).map_or_else(|| format!("{d}{c}"), String::from),
                None => c.to_string(),
            };
            Out::Text(t)
        }
        Key::Dead(d) => {
            if s.dead.take() == Some(d) {
                return Some(Out::Text(d.to_string()));
            }
            s.dead = Some(d);
            return None;
        }
        Key::Space => Out::Text(s.dead.take().map_or(" ".into(), String::from)),
        Key::Back => {
            if s.dead.take().is_some() {
                return None;
            }
            Out::Backspace
        }
        Key::Enter => Out::Enter,
        Key::Shift => {
            s.shift = match s.shift {
                Shift::Off => Shift::Once,
                Shift::Once => Shift::Lock,
                Shift::Lock => Shift::Off,
            };
            return None;
        }
        Key::Symbols => {
            s.symbols = !s.symbols;
            return None;
        }
    };
    Some(out)
}

const LANGS: [(Lang, &str); 2] = [(Lang::De, "Deutsch"), (Lang::Es, "Español")];

fn variants(lang: Lang, c: char) -> &'static str {
    match (lang, c) {
        (Lang::De, 'a') => "äáàâæ",
        (Lang::De, 'o') => "öóòôœ",
        (Lang::De, 'u') => "üúùû",
        (_, 'a') => "áàäâª",
        (_, 'o') => "óòöôº",
        (_, 'u') => "úüùû",
        (_, 'e') => "éèëê",
        (_, 'i') => "íìïî",
        (_, 'n') => "ñń",
        (_, 's') => "ßś",
        (_, 'c') => "çć",
        (_, '?') => "¿",
        (_, '!') => "¡",
        (_, '.') => "…·",
        (_, ',') => ";:",
        (_, '-') => "–—_",
        (_, '€') => "$£¥¢",
        (_, '"') => "„“”«»",
        (_, '\'') => "‚‘’",
        (_, '0') => "°",
        _ => "",
    }
}

/// What a long press on `k` offers, as shown.
pub fn alternatives(s: &State, k: Key) -> Vec<String> {
    match k {
        Key::Char(c) => variants(s.lang, c)
            .chars()
            .map(|v| shifted(v, s.shift).to_string())
            .collect(),
        Key::Space => LANGS.iter().map(|(_, n)| n.to_string()).collect(),
        _ => Vec::new(),
    }
}

/// Where the selection starts when the alternatives open.
fn first(s: &State, k: Key) -> usize {
    match k {
        Key::Space => LANGS.iter().position(|(l, _)| *l == s.lang).unwrap_or(0),
        _ => 0,
    }
}

/// Lifting the finger off `k`, with alternative `alt` chosen if any.
pub fn release(s: &mut State, k: Key, alt: Option<usize>) -> Option<Out> {
    match (k, alt) {
        (Key::Char(c), Some(i)) => {
            let v = variants(s.lang, c).chars().nth(i)?;
            press(s, Key::Char(v))
        }
        (Key::Space, Some(i)) => {
            s.lang = LANGS.get(i)?.0;
            s.dead = None;
            None
        }
        _ => press(s, k),
    }
}

thread_local! {
    static OUT: RefCell<Vec<Out>> = const { RefCell::new(Vec::new()) };
}

/// Takes what the keys sent since the last call.
pub fn drain() -> Vec<Out> {
    OUT.with(|q| std::mem::take(&mut *q.borrow_mut()))
}

fn rows(s: &State) -> [&'static str; 3] {
    match (s.symbols, s.lang) {
        (true, _) => SYMBOLS,
        (false, Lang::De) => DE,
        (false, Lang::Es) => ES,
    }
}

fn label(s: &State, k: Key) -> String {
    match k {
        Key::Char(c) if !s.symbols => shifted(c, s.shift).to_string(),
        Key::Char(c) | Key::Dead(c) => c.to_string(),
        Key::Shift => if s.shift == Shift::Lock { "⇪" } else { "⇧" }.into(),
        Key::Back => "⌫".into(),
        Key::Enter => "⏎".into(),
        Key::Space => match s.lang {
            Lang::De => "Deutsch".into(),
            Lang::Es => "Español".into(),
        },
        Key::Symbols => if s.symbols { "ABC" } else { "?123" }.into(),
    }
}

/// The keys of each row, top to bottom.
pub fn layout(s: &State) -> Vec<Vec<(Key, f32)>> {
    let [r1, r2, r3] = rows(s);
    let chars = |r: &str| r.chars().map(|c| (Key::Char(c), 1.0)).collect::<Vec<_>>();
    let mut third = vec![(Key::Shift, 1.5)];
    third.extend(chars(r3));
    if s.lang == Lang::Es && !s.symbols {
        third.push((Key::Dead('´'), 1.0));
    }
    third.push((Key::Back, 1.5));
    vec![
        chars(r1),
        chars(r2),
        third,
        vec![
            (Key::Symbols, 1.5),
            (Key::Char(','), 1.0),
            (Key::Space, 5.0),
            (Key::Char('.'), 1.0),
            (Key::Enter, 1.5),
        ],
    ]
}

/// Holding a key this long opens its alternatives.
const LONG_PRESS: Duration = Duration::from_millis(350);
/// Width of one alternative in the popup, and how far the finger slides to the next.
const CELL: f32 = 40.0;
/// Transparent space above the keys that previews of the top row pop into.
pub const OVERHANG: f32 = 64.0;
/// Held backspace starts repeating after this, then deletes once per `REPEAT`.
const REPEAT_DELAY: Duration = Duration::from_millis(400);
const REPEAT: Duration = Duration::from_millis(60);
/// Space between drawn keys: half of it on each side of a key, which still
/// takes touches there, so a finger between two keys hits one of them.
const GAP_X: f32 = 5.0;
const GAP_Y: f32 = 10.0;
/// How far a pressed key grows on each side.
const GROW: f32 = 2.5;

fn emit(o: Option<Out>) {
    if let Some(o) = o {
        OUT.with(|q| q.borrow_mut().push(o));
    }
}

/// A key: it takes the press itself, for previews, long presses and sliding.
struct KeyCap {
    kids: Vec<Element>,
    style: Style,
    at: (usize, usize),
    key: Key,
    h: Handle<State>,
    /// How many alternatives, and the one selected when they open.
    alts: usize,
    start: usize,
    /// The popup opens leftwards, its first alternative on the right.
    right: bool,
    fill: Role,
    pressed: bool,
}

/// A key's own state, outside the keyboard's: its press animation, and
/// whether the finger is still on it when a timer fires.
#[derive(Default)]
struct Local {
    held: bool,
    grow: Animated<f32>,
}

impl Widget for KeyCap {
    fn style(&self) -> Style {
        self.style.clone()
    }
    fn children(&self) -> &[Element] {
        &self.kids
    }
    fn children_mut(&mut self) -> &mut [Element] {
        &mut self.kids
    }
    fn event(&self, ev: &Event, cx: &mut EventCx) {
        let &KeyCap { at, key, alts, start, right, .. } = self;
        let dir = if right { -1.0 } else { 1.0 };
        let mine = move |s: &State| s.pressed.filter(|p| p.at == at);
        let held = |cx: &mut EventCx, on: Option<bool>| {
            cx.with_state(|l: &mut Local, _| {
                if let Some(on) = on {
                    l.held = on;
                }
                l.held
            })
        };
        match *ev {
            Event::PointerDown { x, .. } => {
                cx.capture();
                held(cx, Some(true));
                let since = Instant::now();
                if key == Key::Back {
                    cx.wake_at(since + REPEAT_DELAY);
                } else if alts > 0 {
                    cx.wake_at(since + LONG_PRESS);
                }
                cx.update(self.h, move |s| {
                    s.pressed = Some(Press { at, since, x0: x, long: false, sel: start });
                    // Deletes on press, so a held key's first repeat follows it.
                    if key == Key::Back {
                        emit(press(s, key));
                    }
                });
            }
            Event::Timer if key == Key::Back => {
                if held(cx, None) {
                    emit(Some(Out::Backspace));
                    cx.wake_at(Instant::now() + REPEAT);
                }
            }
            Event::Timer => cx.update(self.h, move |s| {
                if let Some(p) = &mut s.pressed
                    && p.at == at
                    && Instant::now() >= p.since + LONG_PRESS
                {
                    p.long = true;
                }
            }),
            Event::PointerMove { x, .. } => cx.update(self.h, move |s| {
                if let Some(p) = &mut s.pressed
                    && p.at == at
                    && p.long
                {
                    let i = start as f32 + dir * ((x - p.x0) / CELL).round();
                    p.sel = i.clamp(0.0, alts.saturating_sub(1) as f32) as usize;
                }
            }),
            Event::PointerUp { .. } => {
                held(cx, Some(false));
                cx.update(self.h, move |s| {
                    if let Some(p) = mine(s) {
                        s.pressed = None;
                        if key != Key::Back {
                            emit(release(s, key, p.long.then_some(p.sel)));
                        }
                    }
                });
            }
            Event::Cancel => {
                held(cx, Some(false));
                cx.update(self.h, move |s| {
                    if mine(s).is_some() {
                        s.pressed = None;
                    }
                });
            }
            _ => {}
        }
    }
    /// The key's face, inset from its touch area by half the gap; a pressed key grows.
    fn paint(&self, cx: &mut PaintCx) {
        let (now, pressed) = (cx.now, self.pressed);
        let (g, moving) = cx.with_state(|l: &mut Local, _| {
            l.grow.to(if pressed { 1.0 } else { 0.0 }, now, Duration::from_millis(90), ease::out_cubic);
            (l.grow.get(now), l.grow.running(now))
        });
        if moving {
            cx.request_frame();
        }
        let r = cx.rect;
        let (dx, dy) = (GAP_X / 2.0 - GROW * g, GAP_Y / 2.0 - GROW * g);
        let face = Rect::new(r.x + dx, r.y + dy, r.w - 2.0 * dx, r.h - 2.0 * dy);
        let color = cx.color(self.fill);
        cx.fill(face, 6.0 + 2.0 * g, color);
    }
}

/// Floats its child above the key it's in, over everything and without taking input.
struct Above([Element; 1]);

impl Widget for Above {
    fn layer(&self) -> Option<Layer> {
        Some(Layer::Parent)
    }
    fn inert(&self) -> bool {
        true
    }
    fn children(&self) -> &[Element] {
        &self.0
    }
    fn children_mut(&mut self) -> &mut [Element] {
        &mut self.0
    }
}

/// `pop` placed above its key: as wide as the key, or from its left or right edge.
fn above(mut pop: dfui::widgets::Container, wide: bool, right: bool) -> Element {
    let st = pop.style_mut();
    let (zero, auto) = (LengthPercentageAuto::length(0.0), LengthPercentageAuto::auto());
    st.position = Position::Absolute;
    st.inset.bottom = LengthPercentageAuto::percent(1.0);
    st.margin.bottom = LengthPercentageAuto::length(6.0);
    st.inset.left = if wide && right { auto } else { zero };
    st.inset.right = if wide && !right { auto } else { zero };
    if wide {
        st.size.width = Dimension::max_content();
    }
    Element::new(Above([pop.into()]))
}

fn popup(s: &State, k: Key, p: Press, right: bool) -> Option<Element> {
    let card = |c: dfui::widgets::Container| c.bg(Role::Selected).radius(8.0).shadow(dfui::Elevation::High);
    if p.long {
        let mut alts: Vec<_> = alternatives(s, k).into_iter().enumerate().collect();
        if right {
            alts.reverse();
        }
        let cells = alts.into_iter().map(|(i, a)| {
            let wide = a.chars().count() > 1;
            let mut c = container(text(a).size(if wide { 18.0 } else { 24.0 }))
                .radius(6.0)
                .padding_xy(if wide { 12.0 } else { 0.0 }, 0.0)
                .min_width(CELL - 4.0)
                .height(52.0)
                .align(dfui::taffy::AlignItems::CENTER)
                .justify(dfui::taffy::JustifyContent::CENTER);
            if i == p.sel {
                c = c.bg(Role::Accent).content(Role::OnAccent);
            }
            c.into()
        });
        return Some(above(card(row(cells).gap(4.0).padding(4.0)), true, right));
    }
    let preview = matches!(k, Key::Char(_) | Key::Dead(_));
    preview.then(|| {
        let c = container(text(label(s, k)).size(30.0))
            .height(58.0)
            .align(dfui::taffy::AlignItems::CENTER)
            .justify(dfui::taffy::JustifyContent::CENTER);
        above(card(c), false, right)
    })
}

fn key(s: &State, h: Handle<State>, at: (usize, usize), k: Key, grow: f32, right: bool) -> Element {
    let pressed = s.pressed.filter(|p| p.at == at);
    let lit = matches!(k, Key::Shift if s.shift != Shift::Off)
        || matches!(k, Key::Dead(_) if s.dead.is_some());
    let fill = match k {
        _ if lit => Role::Accent,
        _ if pressed.is_some() => Role::Selected,
        Key::Char(_) | Key::Space | Key::Dead(_) => Role::Surface,
        _ => Role::Track,
    };
    let (size, ink) = match k {
        Key::Space => (14.0, Role::Muted),
        _ if lit => (20.0, Role::OnAccent),
        _ => (20.0, Role::Ink),
    };
    let cap = container(text(label(s, k)).size(size))
        .content(ink)
        .fill()
        .align(dfui::taffy::AlignItems::CENTER)
        .justify(dfui::taffy::JustifyContent::CENTER);
    let mut kids = vec![cap.into()];
    kids.extend(pressed.and_then(|p| popup(s, k, p, right)));
    let alts = alternatives(s, k).len();
    let style = Style {
        flex_grow: grow,
        flex_basis: Dimension::length(0.0),
        min_size: dfui::taffy::Size { width: LengthPercentageAuto::length(0.0), height: LengthPercentageAuto::auto() },
        display: dfui::taffy::Display::Flex,
        ..Style::default()
    };
    let start = first(s, k);
    let pressed = pressed.is_some();
    Element::new(KeyCap { kids, style, at, key: k, h, alts, start, right, fill, pressed })
}

pub struct Keyboard;

impl App for Keyboard {
    fn view(&self) -> Element {
        stateful(|s: &State, h| {
            let rows = layout(s).into_iter().enumerate().map(|(r, keys)| {
                let n = keys.len();
                let keys = keys
                    .into_iter()
                    .enumerate()
                    .map(|(c, (k, grow))| key(s, h, (r, c), k, grow, k != Key::Space && c * 2 >= n));
                row(keys).fill().into()
            });
            let keys = column(rows).padding_xy(2.0, 1.0).bg(Role::Background).fill();
            column([keys.into()]).padding_top(OVERHANG).fill()
        })
        .fill()
        .into()
    }

    /// The strip above the keys shows the app through it.
    fn background(&self) -> Color {
        Color::TRANSPARENT
    }

    fn theme(&self) -> Theme {
        Theme::from_colors(
            Color::hex(0x1b1d22),
            Color::hex(0x3a3e47),
            Color::hex(0xf2f2f2),
            Color::hex(0x4f8cff),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(s: &mut State, keys: &[Key]) -> String {
        let mut t = String::new();
        for &k in keys {
            match press(s, k) {
                Some(Out::Text(x)) => t += &x,
                Some(Out::Backspace) => {
                    t.pop();
                }
                Some(Out::Enter) => t.push('\n'),
                None => {}
            }
        }
        t
    }

    #[test]
    fn shift_dead_keys_and_layouts() {
        use Key::*;
        let mut s = State::default();
        assert_eq!(typed(&mut s, &[Shift, Char('ü'), Char('b')]), "Üb");
        assert_eq!(typed(&mut s, &[Shift, Shift, Char('a'), Char('ß'), Shift, Char('a')]), "Aßa");
        s.lang = super::Lang::Es;
        assert_eq!(typed(&mut s, &[Dead('´'), Char('a'), Dead('´'), Char('n'), Dead('´'), Space]), "á´n´");
        assert_eq!(typed(&mut s, &[Shift, Dead('´'), Char('e'), Dead('´'), Back, Char('x')]), "Éx");
        assert!(layout(&s)[2].contains(&(Dead('´'), 1.0)));
        assert!(layout(&s)[1].contains(&(Char('ñ'), 1.0)));
        release(&mut s, Key::Space, Some(0));
        assert!(layout(&s)[0].contains(&(Char('z'), 1.0)) && layout(&s)[0].len() == 11);
    }

    #[test]
    fn long_press_choices() {
        let mut s = State::default();
        assert_eq!(alternatives(&s, Key::Char('a'))[0], "ä");
        press(&mut s, Key::Shift);
        assert_eq!(release(&mut s, Key::Char('a'), Some(1)), Some(Out::Text("Á".into())));
        assert_eq!(s.shift, Shift::Off);
        assert_eq!(release(&mut s, Key::Char('a'), None), Some(Out::Text("a".into())));
        assert_eq!(release(&mut s, Key::Space, Some(1)), None);
        assert_eq!(s.lang, Lang::Es);
        assert_eq!(alternatives(&s, Key::Char('a'))[0], "á");
        assert_eq!(release(&mut s, Key::Space, None), Some(Out::Text(" ".into())));
        assert!(alternatives(&s, Key::Char('q')).is_empty());
    }
}
