//! Albero di split stile tmux. Ogni foglia è un pane (terminale o editor),
//! ogni nodo interno divide lo spazio in due lungo un asse con un rapporto.

use serde::{Deserialize, Serialize};

/// Identificatore stabile di un pane all'interno di spritzer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PaneId(pub u32);

/// Asse lungo cui è divisa la regione.
/// `Vertical` = pane affiancati (separatore verticale, tmux `%`),
/// `Horizontal` = pane impilati (separatore orizzontale, tmux `"`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Axis {
    Vertical,
    Horizontal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

pub use super::geom::Rect;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Node {
    Leaf(PaneId),
    Split {
        axis: Axis,
        /// Quota del primo figlio, in (0, 1).
        ratio: f32,
        a: Box<Node>,
        b: Box<Node>,
    },
}

const MIN_RATIO: f32 = 0.05;

/// Parte del riquadro, da ciascun bordo, in cui il rilascio di un pane trascinato lo mette da
/// quel lato; il resto è il centro (scambio).
pub const DROP_EDGE_FRAC: f32 = 0.3;

/// Layout di una tab: albero, pane con focus ed eventuale zoom.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub root: Node,
    pub focus: PaneId,
    #[serde(default)]
    pub zoomed: bool,
}

/// Separatore fra due figli di uno split, usato per il drag col mouse.
#[derive(Clone, Debug, PartialEq)]
pub struct Divider {
    /// Percorso dalla radice al nodo split (false = a, true = b).
    pub path: Vec<bool>,
    pub axis: Axis,
    pub rect: Rect,
    /// Regione occupata dallo split, per convertire la posizione del mouse in ratio.
    pub parent: Rect,
}

impl Layout {
    pub fn new(first: PaneId) -> Self {
        Self { root: Node::Leaf(first), focus: first, zoomed: false }
    }

    pub fn panes(&self) -> Vec<PaneId> {
        let mut out = Vec::new();
        collect(&self.root, &mut out);
        out
    }

    pub fn contains(&self, id: PaneId) -> bool {
        self.panes().contains(&id)
    }

    /// Divide il pane `target` mettendo `new` dopo di esso (a destra o sotto) e gli dà il focus.
    pub fn split(&mut self, target: PaneId, axis: Axis, new: PaneId) -> bool {
        let done = replace_leaf(&mut self.root, target, &mut |leaf| Node::Split {
            axis,
            ratio: 0.5,
            a: Box::new(leaf),
            b: Box::new(Node::Leaf(new)),
        });
        if done {
            self.focus = new;
            self.zoomed = false;
        }
        done
    }

    /// Mette `new` al posto di `old` nello stesso riquadro (stesso split e stesse proporzioni);
    /// il focus passa a `new` se era su `old`. False se `old` non c'è.
    pub fn replace_pane(&mut self, old: PaneId, new: PaneId) -> bool {
        let done = replace_leaf(&mut self.root, old, &mut |_| Node::Leaf(new));
        if done && self.focus == old {
            self.focus = new;
        }
        done
    }

    /// Rimuove un pane; il fratello prende il suo posto. Restituisce false se è l'ultimo pane
    /// (la tab va chiusa dal chiamante) o se il pane non esiste.
    pub fn close(&mut self, id: PaneId) -> bool {
        if matches!(self.root, Node::Leaf(p) if p == id) {
            return false;
        }
        if !remove_leaf(&mut self.root, id) {
            return false;
        }
        if self.focus == id {
            self.focus = first_leaf(&self.root);
        }
        self.zoomed = false;
        true
    }

    pub fn toggle_zoom(&mut self) {
        // Lo zoom ha senso solo con più pane.
        self.zoomed = !self.zoomed && matches!(self.root, Node::Split { .. });
    }

    /// Calcola il rettangolo di ogni pane visibile. `gap` è lo spessore del separatore.
    pub fn rects(&self, area: Rect, gap: f32) -> Vec<(PaneId, Rect)> {
        if self.zoomed {
            return vec![(self.focus, area)];
        }
        let mut out = Vec::new();
        layout_node(&self.root, area, gap, &mut out);
        out
    }

    pub fn dividers(&self, area: Rect, gap: f32) -> Vec<Divider> {
        let mut out = Vec::new();
        if !self.zoomed {
            dividers_node(&self.root, area, gap, &mut Vec::new(), &mut out);
        }
        out
    }

    /// Imposta il ratio dello split indicato da `path` (da drag del separatore).
    pub fn set_ratio(&mut self, path: &[bool], ratio: f32) {
        if let Some(Node::Split { ratio: r, .. }) = node_at_mut(&mut self.root, path) {
            *r = ratio.clamp(MIN_RATIO, 1.0 - MIN_RATIO);
        }
    }

    /// Separatore sotto il punto, con una zona sensibile larga `slop` DIP per lato oltre al gap.
    /// A parità di distanza vince lo split più annidato (più specifico).
    pub fn divider_at(&self, area: Rect, gap: f32, slop: f32, x: f32, y: f32) -> Option<Divider> {
        let mut best: Option<(f32, Divider)> = None;
        for d in self.dividers(area, gap) {
            let r = d.rect;
            // La zona si estende solo lungo l'asse perpendicolare al separatore.
            let hit = match d.axis {
                Axis::Vertical => Rect::new(r.x - slop, r.y, r.w + 2.0 * slop, r.h),
                Axis::Horizontal => Rect::new(r.x, r.y - slop, r.w, r.h + 2.0 * slop),
            };
            if !hit.contains(x, y) {
                continue;
            }
            let dist = match d.axis {
                Axis::Vertical => (x - (r.x + r.w / 2.0)).abs(),
                Axis::Horizontal => (y - (r.y + r.h / 2.0)).abs(),
            };
            if best.as_ref().is_none_or(|(bd, _)| dist <= *bd) {
                best = Some((dist, d));
            }
        }
        best.map(|(_, d)| d)
    }

    /// Ratio che porta il separatore `d` sotto la posizione del mouse, lasciando almeno
    /// `min_px` DIP a ciascun lato (se lo spazio non basta, resta al centro).
    pub fn drag_ratio(d: &Divider, gap: f32, min_px: f32, x: f32, y: f32) -> f32 {
        let (pos, origin, total) = match d.axis {
            Axis::Vertical => (x, d.parent.x, d.parent.w - gap),
            Axis::Horizontal => (y, d.parent.y, d.parent.h - gap),
        };
        if total <= 0.0 {
            return 0.5;
        }
        let raw = (pos - origin - gap / 2.0) / total;
        let lim = (min_px / total).max(MIN_RATIO);
        if lim >= 0.5 {
            return 0.5;
        }
        raw.clamp(lim, 1.0 - lim)
    }

    /// Ridimensiona il pane con focus spostando il separatore più vicino nella direzione data.
    pub fn resize_focused(&mut self, dir: Dir, delta: f32) -> bool {
        let axis = match dir {
            Dir::Left | Dir::Right => Axis::Vertical,
            Dir::Up | Dir::Down => Axis::Horizontal,
        };
        let grow = matches!(dir, Dir::Right | Dir::Down);
        let Some(path) = path_to(&self.root, self.focus) else { return false };
        // Risale verso la radice cercando il primo split sull'asse giusto.
        for depth in (0..path.len()).rev() {
            if let Some(Node::Split { axis: a, ratio, .. }) = node_at_mut(&mut self.root, &path[..depth]) && *a == axis {
                let d = if grow { delta } else { -delta };
                *ratio = (*ratio + d).clamp(MIN_RATIO, 1.0 - MIN_RATIO);
                return true;
            }
        }
        false
    }

    /// Sposta il focus al pane adiacente nella direzione data (geometria, come tmux).
    pub fn focus_dir(&mut self, dir: Dir) -> bool {
        let area = Rect::new(0.0, 0.0, 1000.0, 1000.0);
        let rects = {
            let z = self.zoomed;
            self.zoomed = false;
            let r = self.rects(area, 0.0);
            self.zoomed = z;
            r
        };
        let Some(cur) = rects.iter().find(|(id, _)| *id == self.focus).map(|(_, r)| *r) else {
            return false;
        };
        const EPS: f32 = 0.5;
        let best = rects
            .iter()
            .filter(|(id, _)| *id != self.focus)
            .filter(|(_, r)| match dir {
                // Il candidato deve stare oltre il bordo e sovrapporsi sull'altro asse.
                Dir::Left => r.x + r.w <= cur.x + EPS && overlap(r.y, r.h, cur.y, cur.h),
                Dir::Right => r.x >= cur.x + cur.w - EPS && overlap(r.y, r.h, cur.y, cur.h),
                Dir::Up => r.y + r.h <= cur.y + EPS && overlap(r.x, r.w, cur.x, cur.w),
                Dir::Down => r.y >= cur.y + cur.h - EPS && overlap(r.x, r.w, cur.x, cur.w),
            })
            .min_by(|(_, a), (_, b)| {
                let da = dist(dir, &cur, a);
                let db = dist(dir, &cur, b);
                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
            });
        match best {
            Some((id, _)) => {
                self.focus = *id;
                self.zoomed = false;
                true
            }
            None => false,
        }
    }

    /// Pane sotto il punto (per click del mouse).
    pub fn pane_at(&self, area: Rect, gap: f32, x: f32, y: f32) -> Option<PaneId> {
        self.rects(area, gap).into_iter().find(|(_, r)| r.contains(x, y)).map(|(id, _)| id)
    }

    /// Scambia il pane con focus con il successivo/precedente in ordine di lettura.
    pub fn swap_focused(&mut self, forward: bool) -> bool {
        let panes = self.panes();
        if panes.len() < 2 {
            return false;
        }
        let i = panes.iter().position(|p| *p == self.focus).unwrap_or(0);
        let j = if forward { (i + 1) % panes.len() } else { (i + panes.len() - 1) % panes.len() };
        let (a, b) = (panes[i], panes[j]);
        swap_ids(&mut self.root, a, b);
        true
    }

    /// Scambia di posto i terminali `a` e `b` della pagina: split e proporzioni restano,
    /// cambiano solo i terminali nelle foglie. False (nulla cambia) se `a == b`, se uno dei
    /// due non è in pagina, con un solo pane o con un pane in zoom.
    pub fn swap_panes(&mut self, a: PaneId, b: PaneId) -> bool {
        if a == b || self.zoomed {
            return false;
        }
        let panes = self.panes();
        if panes.len() < 2 || !panes.contains(&a) || !panes.contains(&b) {
            return false;
        }
        swap_ids(&mut self.root, a, b);
        true
    }

    /// Sposta `dragged` dal lato `side` di `target`: la foglia trascinata esce (il fratello ne
    /// prende il posto, come in [`Layout::close`]), `target` si divide a metà e il focus va a
    /// `dragged`. Le proporzioni degli altri split restano. False (nulla cambia) se `dragged ==
    /// target`, se uno dei due non è in pagina, con un pane in zoom o se `dragged` è già il
    /// fratello di `target` da quel lato.
    pub fn move_pane(&mut self, dragged: PaneId, target: PaneId, side: Dir) -> bool {
        if dragged == target || self.zoomed || !self.contains(dragged) || !self.contains(target) {
            return false;
        }
        let axis = match side {
            Dir::Left | Dir::Right => Axis::Vertical,
            Dir::Up | Dir::Down => Axis::Horizontal,
        };
        let first = matches!(side, Dir::Left | Dir::Up);
        let pair = if first { (dragged, target) } else { (target, dragged) };
        if has_pair(&self.root, axis, pair) {
            return false;
        }
        remove_leaf(&mut self.root, dragged);
        replace_leaf(&mut self.root, target, &mut |leaf| {
            let (mut a, mut b) = (Box::new(Node::Leaf(dragged)), Box::new(leaf));
            if !first {
                std::mem::swap(&mut a, &mut b);
            }
            Node::Split { axis, ratio: 0.5, a, b }
        });
        self.focus = dragged;
        true
    }

    /// Riquadro che `dragged` avrà in `area` rilasciato dal lato `side` di `target` (quello di
    /// adesso, se è già lì). `None` se lo spostamento non si può fare o se lascia `dragged` o
    /// `target` più piccoli di `min_w` × `min_h`.
    #[allow(clippy::too_many_arguments)]
    pub fn move_preview(&self, dragged: PaneId, target: PaneId, side: Dir, area: Rect, gap: f32, min_w: f32, min_h: f32) -> Option<Rect> {
        if dragged == target || self.zoomed || !self.contains(dragged) || !self.contains(target) {
            return None;
        }
        let mut after = self.clone();
        let moved = after.move_pane(dragged, target, side);
        let rects = after.rects(area, gap);
        let rect_of = |id| rects.iter().find(|(p, _)| *p == id).map(|(_, r)| *r);
        let (d, t) = (rect_of(dragged)?, rect_of(target)?);
        let fits = |r: Rect| r.w >= min_w && r.h >= min_h;
        (!moved || (fits(d) && fits(t))).then_some(d)
    }
}

/// Lato del riquadro `r` scelto rilasciando un pane nel punto (x, y): il bordo più vicino in
/// proporzione, se entro [`DROP_EDGE_FRAC`]; `None` al centro.
pub fn drop_side(r: Rect, x: f32, y: f32) -> Option<Dir> {
    [(Dir::Left, (x - r.x) / r.w), (Dir::Right, (r.x + r.w - x) / r.w), (Dir::Up, (y - r.y) / r.h), (Dir::Down, (r.y + r.h - y) / r.h)]
        .into_iter()
        .filter(|(_, d)| *d < DROP_EDGE_FRAC)
        .min_by(|(_, a), (_, b)| a.total_cmp(b))
        .map(|(side, _)| side)
}

fn overlap(a: f32, al: f32, b: f32, bl: f32) -> bool {
    a < b + bl && b < a + al
}

fn dist(dir: Dir, cur: &Rect, r: &Rect) -> f32 {
    let (primary, secondary) = match dir {
        Dir::Left => (cur.x - (r.x + r.w), (r.cy() - cur.cy()).abs()),
        Dir::Right => (r.x - (cur.x + cur.w), (r.cy() - cur.cy()).abs()),
        Dir::Up => (cur.y - (r.y + r.h), (r.cx() - cur.cx()).abs()),
        Dir::Down => (r.y - (cur.y + cur.h), (r.cx() - cur.cx()).abs()),
    };
    primary.max(0.0) * 1000.0 + secondary
}

fn collect(n: &Node, out: &mut Vec<PaneId>) {
    match n {
        Node::Leaf(id) => out.push(*id),
        Node::Split { a, b, .. } => {
            collect(a, out);
            collect(b, out);
        }
    }
}

fn first_leaf(n: &Node) -> PaneId {
    match n {
        Node::Leaf(id) => *id,
        Node::Split { a, .. } => first_leaf(a),
    }
}

fn replace_leaf(n: &mut Node, target: PaneId, f: &mut dyn FnMut(Node) -> Node) -> bool {
    match n {
        Node::Leaf(id) if *id == target => {
            let old = std::mem::replace(n, Node::Leaf(target));
            *n = f(old);
            true
        }
        Node::Leaf(_) => false,
        Node::Split { a, b, .. } => replace_leaf(a, target, f) || replace_leaf(b, target, f),
    }
}

fn remove_leaf(n: &mut Node, id: PaneId) -> bool {
    let Node::Split { a, b, .. } = n else { return false };
    let keep = if matches!(**a, Node::Leaf(p) if p == id) {
        Some((**b).clone())
    } else if matches!(**b, Node::Leaf(p) if p == id) {
        Some((**a).clone())
    } else {
        None
    };
    match keep {
        Some(k) => {
            *n = k;
            true
        }
        None => remove_leaf(a, id) || remove_leaf(b, id),
    }
}

/// C'è uno split lungo `axis` con per figli proprio le due foglie `pair`, in quest'ordine.
fn has_pair(n: &Node, axis: Axis, pair: (PaneId, PaneId)) -> bool {
    let Node::Split { axis: x, a, b, .. } = n else { return false };
    (*x == axis && matches!((&**a, &**b), (Node::Leaf(p), Node::Leaf(q)) if (*p, *q) == pair)) || has_pair(a, axis, pair) || has_pair(b, axis, pair)
}

fn split_rect(area: Rect, axis: Axis, ratio: f32, gap: f32) -> (Rect, Rect, Rect) {
    match axis {
        Axis::Vertical => {
            let wa = ((area.w - gap) * ratio).round().max(0.0);
            let a = Rect::new(area.x, area.y, wa, area.h);
            let div = Rect::new(area.x + wa, area.y, gap, area.h);
            let b = Rect::new(area.x + wa + gap, area.y, (area.w - wa - gap).max(0.0), area.h);
            (a, div, b)
        }
        Axis::Horizontal => {
            let ha = ((area.h - gap) * ratio).round().max(0.0);
            let a = Rect::new(area.x, area.y, area.w, ha);
            let div = Rect::new(area.x, area.y + ha, area.w, gap);
            let b = Rect::new(area.x, area.y + ha + gap, area.w, (area.h - ha - gap).max(0.0));
            (a, div, b)
        }
    }
}

fn layout_node(n: &Node, area: Rect, gap: f32, out: &mut Vec<(PaneId, Rect)>) {
    match n {
        Node::Leaf(id) => out.push((*id, area)),
        Node::Split { axis, ratio, a, b } => {
            let (ra, _, rb) = split_rect(area, *axis, *ratio, gap);
            layout_node(a, ra, gap, out);
            layout_node(b, rb, gap, out);
        }
    }
}

fn dividers_node(n: &Node, area: Rect, gap: f32, path: &mut Vec<bool>, out: &mut Vec<Divider>) {
    if let Node::Split { axis, ratio, a, b } = n {
        let (ra, div, rb) = split_rect(area, *axis, *ratio, gap);
        out.push(Divider { path: path.clone(), axis: *axis, rect: div, parent: area });
        path.push(false);
        dividers_node(a, ra, gap, path, out);
        path.pop();
        path.push(true);
        dividers_node(b, rb, gap, path, out);
        path.pop();
    }
}

fn path_to(n: &Node, id: PaneId) -> Option<Vec<bool>> {
    match n {
        Node::Leaf(p) => (*p == id).then(Vec::new),
        Node::Split { a, b, .. } => {
            if let Some(mut p) = path_to(a, id) {
                p.insert(0, false);
                Some(p)
            } else if let Some(mut p) = path_to(b, id) {
                p.insert(0, true);
                Some(p)
            } else {
                None
            }
        }
    }
}

fn node_at_mut<'a>(n: &'a mut Node, path: &[bool]) -> Option<&'a mut Node> {
    match path.split_first() {
        None => Some(n),
        Some((side, rest)) => match n {
            Node::Split { a, b, .. } => node_at_mut(if *side { b } else { a }, rest),
            Node::Leaf(_) => None,
        },
    }
}

fn swap_ids(n: &mut Node, x: PaneId, y: PaneId) {
    match n {
        Node::Leaf(id) => {
            if *id == x {
                *id = y
            } else if *id == y {
                *id = x
            }
        }
        Node::Split { a, b, .. } => {
            swap_ids(a, x, y);
            swap_ids(b, x, y);
        }
    }
}

/// Asse con cui dividere il pane `r` per farci posto a un nuovo pane: impilati se è più alto
/// che largo, altrimenti affiancati (anche se è quadrato).
pub fn split_axis(r: Rect) -> Axis {
    if r.h > r.w { Axis::Horizontal } else { Axis::Vertical }
}

/// True se dividendo `r` lungo `axis` (separatore largo `gap`) ciascuna metà resta almeno
/// `min_w` × `min_h`.
pub fn split_fits(r: Rect, axis: Axis, gap: f32, min_w: f32, min_h: f32) -> bool {
    match axis {
        Axis::Vertical => (r.w - gap) / 2.0 >= min_w && r.h >= min_h,
        Axis::Horizontal => r.w >= min_w && (r.h - gap) / 2.0 >= min_h,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P1: PaneId = PaneId(1);
    const P2: PaneId = PaneId(2);
    const P3: PaneId = PaneId(3);
    const AREA: Rect = Rect { x: 0.0, y: 0.0, w: 100.0, h: 50.0 };

    /// [P1 | [P2 / P3]]
    fn three() -> Layout {
        let mut l = Layout::new(P1);
        assert!(l.split(P1, Axis::Vertical, P2));
        assert!(l.split(P2, Axis::Horizontal, P3));
        l
    }

    #[test]
    fn divider_hit_zone_and_nesting() {
        let l = three();
        let d = l.divider_at(AREA, 1.0, 3.0, 49.0, 10.0).unwrap();
        assert!(d.path.is_empty());
        assert_eq!(d.axis, Axis::Vertical);
        assert!(l.divider_at(AREA, 1.0, 3.0, 40.0, 10.0).is_none());
        // Separatore orizzontale annidato nel lato destro.
        let d = l.divider_at(AREA, 1.0, 3.0, 75.0, 24.0).unwrap();
        assert_eq!(d.path, vec![true]);
        assert_eq!(d.axis, Axis::Horizontal);
        // Non si estende nella metà sinistra.
        assert!(l.divider_at(AREA, 1.0, 3.0, 20.0, 24.0).is_none());
        // Con lo zoom non ci sono separatori.
        let mut z = three();
        z.toggle_zoom();
        assert!(z.divider_at(AREA, 1.0, 3.0, 49.0, 10.0).is_none());
    }

    #[test]
    fn drag_updates_only_that_split() {
        let mut l = three();
        let d = l.divider_at(AREA, 0.0, 3.0, 50.0, 40.0).unwrap();
        let r = Layout::drag_ratio(&d, 0.0, 10.0, 30.0, 0.0);
        assert!((r - 0.3).abs() < 1e-4);
        l.set_ratio(&d.path, r);
        let rects = l.rects(AREA, 0.0);
        assert_eq!(rects[0].1.w, 30.0);
        assert_eq!(rects[1].1.h, 25.0);
        // Trascinare lo split annidato non tocca la radice.
        let d = l.divider_at(AREA, 0.0, 3.0, 70.0, 25.0).unwrap();
        l.set_ratio(&d.path, Layout::drag_ratio(&d, 0.0, 10.0, 0.0, 10.0));
        let rects = l.rects(AREA, 0.0);
        assert_eq!(rects[0].1.w, 30.0);
        assert_eq!(rects[1].1.h, 10.0);
    }

    #[test]
    fn drag_ratio_clamps_to_min_size() {
        let l = three();
        let d = l.divider_at(AREA, 0.0, 3.0, 50.0, 40.0).unwrap();
        assert!((Layout::drag_ratio(&d, 0.0, 10.0, -500.0, 0.0) - 0.1).abs() < 1e-4);
        assert!((Layout::drag_ratio(&d, 0.0, 10.0, 900.0, 0.0) - 0.9).abs() < 1e-4);
        assert_eq!(Layout::drag_ratio(&d, 0.0, 80.0, 10.0, 0.0), 0.5);
    }

    #[test]
    fn split_and_rects() {
        let l = three();
        assert_eq!(l.panes(), vec![P1, P2, P3]);
        assert_eq!(l.focus, P3);
        let r = l.rects(AREA, 0.0);
        assert_eq!(r[0], (P1, Rect::new(0.0, 0.0, 50.0, 50.0)));
        assert_eq!(r[1], (P2, Rect::new(50.0, 0.0, 50.0, 25.0)));
        assert_eq!(r[2], (P3, Rect::new(50.0, 25.0, 50.0, 25.0)));
    }

    #[test]
    fn rects_with_gap_cover_area() {
        let l = three();
        let r = l.rects(AREA, 1.0);
        let total: f32 = r.iter().map(|(_, r)| r.w * r.h).sum();
        // Area totale meno i due separatori (verticale 1x50, orizzontale 49x1).
        assert_eq!(total, 100.0 * 50.0 - 50.0 - 49.0);
    }

    #[test]
    fn replace_keeps_geometry() {
        let mut l = three();
        let before = l.rects(AREA, 0.0);
        assert!(l.replace_pane(P3, PaneId(9)));
        assert_eq!(l.focus, PaneId(9));
        assert_eq!(l.panes(), vec![P1, P2, PaneId(9)]);
        assert_eq!(l.rects(AREA, 0.0)[2].1, before[2].1);
        assert!(!l.replace_pane(P3, P1));
    }

    #[test]
    fn close_promotes_sibling() {
        let mut l = three();
        assert!(l.close(P2));
        assert_eq!(l.panes(), vec![P1, P3]);
        assert!(l.close(P3));
        assert_eq!(l.root, Node::Leaf(P1));
        assert_eq!(l.focus, P1);
        assert!(!l.close(P1), "l'ultimo pane non si chiude");
        assert!(!l.close(PaneId(99)));
    }

    #[test]
    fn focus_moves_geometrically() {
        let mut l = three();
        assert!(l.focus_dir(Dir::Left));
        assert_eq!(l.focus, P1);
        assert!(l.focus_dir(Dir::Right));
        assert!(l.focus == P2 || l.focus == P3);
        l.focus = P2;
        assert!(l.focus_dir(Dir::Down));
        assert_eq!(l.focus, P3);
        assert!(!l.focus_dir(Dir::Down));
        assert!(l.focus_dir(Dir::Up));
        assert_eq!(l.focus, P2);
    }

    #[test]
    fn zoom_shows_only_focus() {
        let mut l = three();
        l.toggle_zoom();
        assert_eq!(l.rects(AREA, 1.0), vec![(P3, AREA)]);
        assert!(l.dividers(AREA, 1.0).is_empty());
        l.toggle_zoom();
        assert_eq!(l.rects(AREA, 1.0).len(), 3);
        let mut single = Layout::new(P1);
        single.toggle_zoom();
        assert!(!single.zoomed);
    }

    #[test]
    fn resize_finds_matching_axis() {
        let mut l = three();
        l.focus = P3;
        // P3 è sotto: l'asse orizzontale è il suo split diretto.
        assert!(l.resize_focused(Dir::Down, 0.1));
        // Verso sinistra risale fino allo split verticale della radice.
        assert!(l.resize_focused(Dir::Left, 0.1));
        let Node::Split { ratio, b, .. } = &l.root else { panic!() };
        assert!((ratio - 0.4).abs() < 1e-6);
        let Node::Split { ratio, .. } = &**b else { panic!() };
        assert!((ratio - 0.6).abs() < 1e-6);
    }

    #[test]
    fn ratio_is_clamped() {
        let mut l = three();
        l.set_ratio(&[], 2.0);
        let Node::Split { ratio, .. } = &l.root else { panic!() };
        assert!((ratio - 0.95).abs() < 1e-6);
    }

    #[test]
    fn dividers_and_hit_test() {
        let l = three();
        let d = l.dividers(AREA, 2.0);
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].path, Vec::<bool>::new());
        assert_eq!(d[1].path, vec![true]);
        assert_eq!(l.pane_at(AREA, 2.0, 10.0, 10.0), Some(P1));
        assert_eq!(l.pane_at(AREA, 2.0, 90.0, 45.0), Some(P3));
    }

    #[test]
    fn swap_and_serde_roundtrip() {
        let mut l = three();
        l.focus = P1;
        assert!(l.swap_focused(true));
        assert_eq!(l.panes(), vec![P2, P1, P3]);
        let json = serde_json::to_string(&l).unwrap();
        let back: Layout = serde_json::from_str(&json).unwrap();
        assert_eq!(back, l);
    }

    #[test]
    fn swap_panes_keeps_splits_and_moves_terminals() {
        let mut l = three();
        let before = l.rects(AREA, 0.0);
        let rect_of = |rects: &[(PaneId, Rect)], id: PaneId| rects.iter().find(|(p, _)| *p == id).unwrap().1;
        // [P1 | [P2 / P3]]: P1 e P3 si scambiano, P2 resta dove era.
        assert!(l.swap_panes(P1, P3));
        assert_eq!(l.panes(), vec![P3, P2, P1]);
        let after = l.rects(AREA, 0.0);
        assert_eq!(rect_of(&after, P1), rect_of(&before, P3));
        assert_eq!(rect_of(&after, P3), rect_of(&before, P1));
        assert_eq!(rect_of(&after, P2), rect_of(&before, P2));
        // Le stesse foglie e gli stessi split: tornare indietro ripristina tutto.
        assert!(l.swap_panes(P3, P1));
        assert_eq!(l.panes(), vec![P1, P2, P3]);
        assert_eq!(l.rects(AREA, 0.0), before);
        // Anche a cavallo di split annidati e con dimensioni cambiate.
        l.set_ratio(&[], 0.3);
        let before = l.rects(AREA, 0.0);
        assert!(l.swap_panes(P1, P2));
        assert_eq!(l.panes(), vec![P2, P1, P3]);
        let after = l.rects(AREA, 0.0);
        assert_eq!(rect_of(&after, P2), rect_of(&before, P1));
        assert_eq!(rect_of(&after, P1), rect_of(&before, P2));
    }

    #[test]
    fn swap_panes_ignores_same_missing_single_or_zoomed() {
        // a == b: nulla cambia.
        let mut l = three();
        let before = l.clone();
        assert!(!l.swap_panes(P1, P1));
        assert_eq!(l, before);
        // Id inesistente: nulla cambia (e l'id esistente non viene rinominato).
        assert!(!l.swap_panes(P1, PaneId(99)));
        assert!(!l.swap_panes(PaneId(98), P1));
        assert_eq!(l, before);
        // Un solo pane.
        let mut single = Layout::new(P1);
        assert!(!single.swap_panes(P1, P2));
        assert_eq!(single.panes(), vec![P1]);
        // Pane in zoom: non si scambia.
        let mut zoomed = three();
        zoomed.toggle_zoom();
        let before = zoomed.clone();
        assert!(!zoomed.swap_panes(P1, P2));
        assert_eq!(zoomed, before);
        assert_eq!(zoomed.panes(), vec![P1, P2, P3]);
    }

    #[test]
    fn move_pane_to_each_side() {
        let leaf = |p| Box::new(Node::Leaf(p));
        for (side, axis, a, b) in [
            (Dir::Left, Axis::Vertical, P3, P1),
            (Dir::Right, Axis::Vertical, P1, P3),
            (Dir::Up, Axis::Horizontal, P3, P1),
            (Dir::Down, Axis::Horizontal, P1, P3),
        ] {
            // [P1 | [P2 / P3]]: P3 esce (P2 prende tutta la colonna) e si affianca a P1.
            let mut l = three();
            l.set_ratio(&[], 0.3);
            l.focus = P1;
            assert!(l.move_pane(P3, P1, side));
            assert_eq!(l.focus, P3);
            let want = Node::Split { axis, ratio: 0.5, a: leaf(a), b: leaf(b) };
            assert_eq!(l.root, Node::Split { axis: Axis::Vertical, ratio: 0.3, a: Box::new(want), b: leaf(P2) });
        }
    }

    #[test]
    fn move_pane_ignores_same_missing_single_zoomed_or_already_there() {
        let mut l = three();
        l.set_ratio(&[true], 0.3);
        let before = l.clone();
        assert!(!l.move_pane(P1, P1, Dir::Left));
        assert!(!l.move_pane(P1, PaneId(99), Dir::Left));
        assert!(!l.move_pane(PaneId(99), P1, Dir::Left));
        // P2 è già sopra P3, e P3 sotto P2: le proporzioni non si toccano.
        assert!(!l.move_pane(P2, P3, Dir::Up));
        assert!(!l.move_pane(P3, P2, Dir::Down));
        assert_eq!(l, before);
        // Dal lato opposto invece si sposta.
        assert!(l.move_pane(P2, P3, Dir::Down));
        assert_eq!(l.panes(), vec![P1, P3, P2]);
        assert!(!Layout::new(P1).move_pane(P1, P2, Dir::Left));
        let mut zoomed = three();
        zoomed.toggle_zoom();
        let before = zoomed.clone();
        assert!(!zoomed.move_pane(P1, P2, Dir::Left));
        assert_eq!(zoomed, before);
    }

    #[test]
    fn move_preview_is_the_resulting_rect_or_none_if_too_small() {
        let l = three();
        // P1 sotto P2: tolto P1, la colonna di destra prende tutta la larghezza.
        assert_eq!(l.move_preview(P1, P2, Dir::Down, AREA, 0.0, 50.0, 10.0), Some(Rect::new(0.0, 13.0, 100.0, 12.0)));
        // Affiancati: la misura è sul layout che risulta (100 di larghezza, non i 50 di adesso).
        assert!(l.move_preview(P1, P2, Dir::Left, AREA, 0.0, 50.0, 25.0).is_some());
        assert_eq!(l.move_preview(P1, P2, Dir::Left, AREA, 0.0, 51.0, 25.0), None);
        assert_eq!(l.move_preview(P1, P2, Dir::Down, AREA, 0.0, 50.0, 13.0), None);
        // Già lì: il riquadro di adesso, qualunque sia il minimo.
        assert_eq!(l.move_preview(P2, P3, Dir::Up, AREA, 0.0, 90.0, 90.0), Some(Rect::new(50.0, 0.0, 50.0, 25.0)));
        assert_eq!(l.move_preview(P2, P2, Dir::Up, AREA, 0.0, 1.0, 1.0), None);
        assert_eq!(l, three());
    }

    #[test]
    fn drop_side_picks_nearest_edge_or_center() {
        let r = Rect::new(100.0, 50.0, 200.0, 100.0);
        assert_eq!(drop_side(r, 200.0, 100.0), None);
        assert_eq!(drop_side(r, 110.0, 100.0), Some(Dir::Left));
        assert_eq!(drop_side(r, 290.0, 100.0), Some(Dir::Right));
        assert_eq!(drop_side(r, 200.0, 55.0), Some(Dir::Up));
        assert_eq!(drop_side(r, 200.0, 145.0), Some(Dir::Down));
        // Il bordo delle zone, al 30%.
        assert_eq!(drop_side(r, 159.0, 100.0), Some(Dir::Left));
        assert_eq!(drop_side(r, 161.0, 100.0), None);
        // Negli angoli decide la distanza in proporzione, non in DIP.
        assert_eq!(drop_side(r, 130.0, 60.0), Some(Dir::Up));
        assert_eq!(drop_side(r, 120.0, 70.0), Some(Dir::Left));
    }

    /// Più alto che largo: impilati; più largo o quadrato: affiancati.
    #[test]
    fn split_axis_by_shape() {
        assert_eq!(split_axis(Rect::new(0.0, 0.0, 400.0, 800.0)), Axis::Horizontal);
        assert_eq!(split_axis(Rect::new(0.0, 0.0, 800.0, 400.0)), Axis::Vertical);
        assert_eq!(split_axis(Rect::new(0.0, 0.0, 500.0, 500.0)), Axis::Vertical);
    }

    /// Le due metà (tolto il separatore) devono restare grandi almeno il minimo.
    #[test]
    fn split_fits_min_size() {
        let r = Rect::new(0.0, 0.0, 401.0, 300.0);
        assert!(split_fits(r, Axis::Vertical, 1.0, 200.0, 300.0));
        assert!(!split_fits(r, Axis::Vertical, 1.0, 201.0, 300.0));
        assert!(!split_fits(r, Axis::Vertical, 1.0, 200.0, 301.0));
        assert!(split_fits(r, Axis::Horizontal, 1.0, 401.0, 149.5));
        assert!(!split_fits(r, Axis::Horizontal, 1.0, 401.0, 150.0));
    }
}
