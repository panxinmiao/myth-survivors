use crate::{Affine2, Rect, Vec2};
use std::collections::BTreeMap;

/// Host-assigned stable identity. Do not derive it from a node's array index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UiId(pub u64);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Length {
    Px(f32),
    #[default]
    Fill,
    Auto,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    #[default]
    Overlay,
    Row,
    Column,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Justify {
    #[default]
    Start,
    Center,
    End,
    SpaceBetween,
}

/// When a captured primary-pointer interaction activates its widget.
/// Menus normally confirm on release; source UIs that acknowledge a press can
/// opt in without changing all other widgets' cancellation behavior.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Activation {
    #[default]
    Release,
    Press,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edges {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Edges {
    pub const fn all(value: f32) -> Self {
        Self {
            left: value,
            top: value,
            right: value,
            bottom: value,
        }
    }

    fn size(self) -> Vec2 {
        Vec2::new(
            nonnegative(self.left) + nonnegative(self.right),
            nonnegative(self.top) + nonnegative(self.bottom),
        )
    }

    fn inset(self, rect: Rect) -> Rect {
        Rect::from_min_size(
            rect.min + Vec2::new(nonnegative(self.left), nonnegative(self.top)),
            rect.size() - self.size(),
        )
    }
}

/// Logical-pixel layout. `anchor` applies within an overlay parent (and the
/// viewport for a root): (0,0) top-left, (.5,.5) centered, (1,1) bottom-right.
/// A row/column divides remaining main-axis space equally among `Fill` children.
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub width: Length,
    pub height: Length,
    pub layout: Layout,
    pub gap: f32,
    pub padding: Edges,
    pub align: Align,
    pub justify: Justify,
    pub anchor: Vec2,
    pub offset: Vec2,
    pub visible: bool,
    pub enabled: bool,
    pub interactive: bool,
    pub focusable: bool,
    pub activation: Activation,
    pub clip: bool,
    /// Paint order among siblings; insertion order is the stable tie-breaker.
    pub z_index: i32,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            width: Length::Fill,
            height: Length::Fill,
            layout: Layout::Overlay,
            gap: 0.0,
            padding: Edges::default(),
            align: Align::Start,
            justify: Justify::Start,
            anchor: Vec2::ZERO,
            offset: Vec2::ZERO,
            visible: true,
            enabled: true,
            interactive: false,
            focusable: false,
            activation: Activation::Release,
            clip: false,
            z_index: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VisualTransform {
    pub translation: Vec2,
    pub scale: Vec2,
    pub rotation: f32,
    pub opacity: f32,
}

impl Default for VisualTransform {
    fn default() -> Self {
        Self {
            translation: Vec2::ZERO,
            scale: Vec2::ONE,
            rotation: 0.0,
            opacity: 1.0,
        }
    }
}

impl VisualTransform {
    pub fn affine(self, center: Vec2) -> Affine2 {
        let scale = if self.scale.is_finite() {
            self.scale
        } else {
            Vec2::ZERO
        };
        let rotation = if self.rotation.is_finite() {
            self.rotation
        } else {
            0.0
        };
        let translation = if self.translation.is_finite() {
            self.translation
        } else {
            Vec2::ZERO
        };
        let mut affine = Affine2::from_scale_rotation_translation(scale, rotation, Vec2::ZERO);
        affine.translation = center + translation - affine.transform_vector(center);
        affine
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color(pub [f32; 4]);

impl Color {
    pub const WHITE: Self = Self([1.0, 1.0, 1.0, 1.0]);
    pub const TRANSPARENT: Self = Self([0.0; 4]);
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    pub width: f32,
    pub color: Color,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FontId(pub u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TextureId(pub u64);

/// Each primitive occupies its node's untransformed layout bounds. More complex
/// widgets are composed from child nodes; styles and assets remain host-owned.
#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    Rect {
        color: Color,
        stroke: Option<Stroke>,
        radius: f32,
    },
    Image {
        texture: TextureId,
        uv: Rect,
        tint: Color,
    },
    Text {
        value: String,
        font: FontId,
        size: f32,
        color: Color,
        align: Align,
    },
}

/// Font shaping and fallback belong to the host's text service. The width passed
/// here is in logical pixels, never multiplied by a hover/animation scale.
pub trait TextMeasure {
    fn measure(&mut self, text: &str, font: FontId, size: f32, max_width: f32) -> Vec2;
}

impl<F> TextMeasure for F
where
    F: FnMut(&str, FontId, f32, f32) -> Vec2,
{
    fn measure(&mut self, text: &str, font: FontId, size: f32, max_width: f32) -> Vec2 {
        self(text, font, size, max_width)
    }
}

/// A clip retains its own transform: applying the child's transform to an
/// ancestor clip would wrongly let a scaled child paint outside its parent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clip {
    pub rect: Rect,
    pub transform: Affine2,
}

impl Clip {
    pub fn contains(self, point: Vec2) -> bool {
        self.transform
            .inverse()
            .is_some_and(|inverse| self.rect.contains(inverse.transform_point(point)))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PaintItem {
    pub node: UiId,
    pub rect: Rect,
    pub transform: Affine2,
    pub opacity: f32,
    pub clips: Vec<Clip>,
    pub primitive: Paint,
}

pub type PaintList = Vec<PaintItem>;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PointerFrame {
    /// Monotonic input frame number, independent of how often layout is run.
    pub frame: u64,
    pub position: Option<Vec2>,
    pub pressed: bool,
    pub released: bool,
    pub cancelled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiEvent {
    Clicked(UiId),
    FocusChanged(Option<UiId>),
    HoverChanged(Option<UiId>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeError {
    MissingParent(UiId),
    Cycle,
}

impl std::fmt::Display for TreeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingParent(id) => write!(f, "UI parent {} does not exist", id.0),
            Self::Cycle => write!(f, "UI parent relation would create a cycle"),
        }
    }
}

impl std::error::Error for TreeError {}

#[derive(Clone, Debug)]
struct Node {
    parent: Option<UiId>,
    order: u64,
    style: Style,
    transform: VisualTransform,
    paint: Vec<Paint>,
    bounds: Rect,
}

#[derive(Default)]
pub struct UiTree {
    nodes: BTreeMap<UiId, Node>,
    serial: u64,
    viewport: Rect,
    hover: Option<UiId>,
    focus: Option<UiId>,
    captured: Option<UiId>,
    captured_activation: Activation,
    pointer_frame: Option<u64>,
    activation_frame: Option<u64>,
}

impl UiTree {
    pub fn new() -> Self {
        Self::default()
    }

    /// Updating a node preserves its identity, transform and interaction state.
    /// Invalid parent changes are rejected before mutating any node.
    pub fn upsert(
        &mut self,
        id: UiId,
        parent: Option<UiId>,
        style: Style,
        paint: Vec<Paint>,
    ) -> Result<(), TreeError> {
        let mut ancestor = parent;
        while let Some(next) = ancestor {
            if next == id {
                return Err(TreeError::Cycle);
            }
            ancestor = self
                .nodes
                .get(&next)
                .ok_or(TreeError::MissingParent(next))?
                .parent;
        }
        if let Some(node) = self.nodes.get_mut(&id) {
            node.parent = parent;
            node.style = style;
            node.paint = paint;
        } else {
            let order = self.serial;
            self.serial = self.serial.wrapping_add(1);
            self.nodes.insert(
                id,
                Node {
                    parent,
                    order,
                    style,
                    paint,
                    transform: VisualTransform::default(),
                    bounds: Rect::default(),
                },
            );
        }
        self.reconcile_input();
        Ok(())
    }

    pub fn remove(&mut self, id: UiId) -> bool {
        if !self.nodes.contains_key(&id) {
            return false;
        }
        for child in self.children(Some(id)) {
            self.remove(child);
        }
        self.nodes.remove(&id);
        self.reconcile_input();
        true
    }

    /// Clear a screen/offer and its input ownership. Input frame guards are kept:
    /// rebuilding a screen during one OS frame cannot replay the same click.
    pub fn clear(&mut self) {
        self.nodes.clear();
        self.hover = None;
        self.focus = None;
        self.captured = None;
    }

    pub fn set_transform(&mut self, id: UiId, transform: VisualTransform) -> bool {
        if let Some(node) = self.nodes.get_mut(&id) {
            node.transform = transform;
            true
        } else {
            false
        }
    }

    pub fn bounds(&self, id: UiId) -> Option<Rect> {
        self.nodes.get(&id).map(|node| node.bounds)
    }

    pub fn visual_bounds(&self, id: UiId) -> Option<Rect> {
        self.bounds(id)
            .map(|bounds| self.global_transform(id).transform_rect(bounds))
    }

    pub fn transform(&self, id: UiId) -> Option<Affine2> {
        self.nodes.get(&id).map(|_| self.global_transform(id))
    }

    pub fn focused(&self) -> Option<UiId> {
        self.focus
    }
    pub fn hovered(&self) -> Option<UiId> {
        self.hover
    }
    pub fn captured(&self) -> Option<UiId> {
        self.captured
    }

    pub fn set_focus(&mut self, id: Option<UiId>) -> bool {
        if id.is_some_and(|id| !self.can_focus(id)) {
            return false;
        }
        self.focus = id;
        true
    }

    /// Compute stable layout bounds. Visual transforms are not consulted.
    pub fn layout(&mut self, viewport: Rect, measure: &mut dyn TextMeasure) {
        self.viewport = viewport;
        let roots = self.children(None);
        for root in roots {
            let size = self.intrinsic(root, viewport.size(), measure);
            let style = &self.nodes[&root].style;
            let min = overlay_min(viewport, size, style.anchor, style.offset);
            self.place(root, Rect::from_min_size(min, size), measure);
        }
        self.reconcile_input();
    }

    pub fn hit_test(&self, position: Vec2) -> Option<UiId> {
        if !self.viewport.contains(position) {
            return None;
        }
        self.paint_order().into_iter().rev().find(|id| {
            let node = &self.nodes[id];
            node.style.interactive
                && self.interactable(*id)
                && self
                    .global_transform(*id)
                    .inverse()
                    .is_some_and(|inverse| node.bounds.contains(inverse.transform_point(position)))
                && self.clips(*id).iter().all(|clip| clip.contains(position))
        })
    }

    /// One pointer transaction per input frame. Press captures the hit node.
    /// The captured activation policy is stable throughout that interaction:
    /// a press-activated widget cannot also activate when the pointer releases.
    pub fn handle_pointer(&mut self, input: PointerFrame) -> Vec<UiEvent> {
        if self.pointer_frame.is_some_and(|frame| input.frame <= frame) {
            return vec![];
        }
        self.pointer_frame = Some(input.frame);
        self.reconcile_input();
        let mut events = vec![];
        if input.cancelled {
            self.captured = None;
            if self.hover.take().is_some() {
                events.push(UiEvent::HoverChanged(None));
            }
            return events;
        }
        let hit = input.position.and_then(|position| self.hit_test(position));
        if hit != self.hover {
            self.hover = hit;
            events.push(UiEvent::HoverChanged(hit));
        }
        if input.pressed {
            self.captured = hit;
            self.captured_activation = hit
                .map(|id| self.nodes[&id].style.activation)
                .unwrap_or_default();
            let focus = hit.filter(|id| self.can_focus(*id));
            if focus != self.focus {
                self.focus = focus;
                events.push(UiEvent::FocusChanged(focus));
            }
            if self.captured_activation == Activation::Press {
                if let Some(id) = hit {
                    if self.activation_frame.is_none_or(|last| input.frame > last) {
                        self.activation_frame = Some(input.frame);
                        events.push(UiEvent::Clicked(id));
                    }
                }
            }
        }
        if input.released {
            if let Some(captured) = self.captured.take().filter(|id| Some(*id) == hit) {
                if self.captured_activation == Activation::Release
                    && self.activation_frame.is_none_or(|last| input.frame > last)
                {
                    self.activation_frame = Some(input.frame);
                    events.push(UiEvent::Clicked(captured));
                }
            }
        }
        events
    }

    pub fn focus_next(&mut self, reverse: bool) -> Option<UiId> {
        let mut nodes: Vec<_> = self
            .logical_order()
            .into_iter()
            .filter(|id| self.can_focus(*id))
            .collect();
        if reverse {
            nodes.reverse();
        }
        self.focus = if nodes.is_empty() {
            None
        } else {
            let index = self
                .focus
                .and_then(|id| nodes.iter().position(|next| *next == id))
                .map_or(0, |index| (index + 1) % nodes.len());
            Some(nodes[index])
        };
        self.focus
    }

    /// Uses the same activation guard as pointer clicks: click + Enter in one
    /// frame cannot submit the same game transaction twice.
    pub fn activate_focused(&mut self, frame: u64) -> Option<UiEvent> {
        if self.activation_frame.is_some_and(|last| frame <= last) {
            return None;
        }
        let focus = self.focus.filter(|id| self.can_focus(*id))?;
        self.activation_frame = Some(frame);
        Some(UiEvent::Clicked(focus))
    }

    pub fn paint(&self) -> PaintList {
        let mut output = vec![];
        for id in self.paint_order() {
            if !self.visible(id) {
                continue;
            }
            let node = &self.nodes[&id];
            let opacity = self.opacity(id);
            if opacity <= 0.0 {
                continue;
            }
            for primitive in &node.paint {
                output.push(PaintItem {
                    node: id,
                    rect: node.bounds,
                    transform: self.global_transform(id),
                    opacity,
                    clips: self.clips(id),
                    primitive: primitive.clone(),
                });
            }
        }
        output
    }

    fn children(&self, parent: Option<UiId>) -> Vec<UiId> {
        let mut nodes: Vec<_> = self
            .nodes
            .iter()
            .filter(|(_, node)| node.parent == parent)
            .map(|(id, node)| (*id, node.order))
            .collect();
        nodes.sort_by_key(|(_, order)| *order);
        nodes.into_iter().map(|(id, _)| id).collect()
    }

    fn paint_children(&self, parent: Option<UiId>) -> Vec<UiId> {
        let mut nodes = self.children(parent);
        nodes.sort_by_key(|id| (self.nodes[id].style.z_index, self.nodes[id].order));
        nodes
    }

    fn paint_order(&self) -> Vec<UiId> {
        fn visit(tree: &UiTree, parent: Option<UiId>, output: &mut Vec<UiId>) {
            for id in tree.paint_children(parent) {
                output.push(id);
                visit(tree, Some(id), output);
            }
        }
        let mut output = vec![];
        visit(self, None, &mut output);
        output
    }

    fn logical_order(&self) -> Vec<UiId> {
        fn visit(tree: &UiTree, parent: Option<UiId>, output: &mut Vec<UiId>) {
            for id in tree.children(parent) {
                output.push(id);
                visit(tree, Some(id), output);
            }
        }
        let mut output = vec![];
        visit(self, None, &mut output);
        output
    }

    fn intrinsic(&self, id: UiId, available: Vec2, measure: &mut dyn TextMeasure) -> Vec2 {
        let node = &self.nodes[&id];
        if !node.style.visible {
            return Vec2::ZERO;
        }
        let style = &node.style;
        let padding = style.padding.size();
        let width = match style.width {
            Length::Px(value) => nonnegative(value),
            _ => available.x,
        };
        let inner = Vec2::new(
            (width - padding.x).max(0.0),
            (available.y - padding.y).max(0.0),
        );
        let mut content = Vec2::ZERO;
        for paint in &node.paint {
            if let Paint::Text {
                value, font, size, ..
            } = paint
            {
                let measured = measure.measure(value, *font, *size, inner.x);
                content.x = content.x.max(nonnegative(measured.x));
                content.y = content.y.max(nonnegative(measured.y));
            }
        }
        let children: Vec<_> = self
            .children(Some(id))
            .into_iter()
            .filter(|child| self.nodes[child].style.visible)
            .collect();
        let mut children_size = Vec2::ZERO;
        for child in &children {
            let child_size = self.intrinsic(*child, inner, measure);
            match style.layout {
                Layout::Row => {
                    children_size.x += child_size.x;
                    children_size.y = children_size.y.max(child_size.y);
                }
                Layout::Column => {
                    children_size.x = children_size.x.max(child_size.x);
                    children_size.y += child_size.y;
                }
                Layout::Overlay => {
                    children_size.x = children_size.x.max(child_size.x);
                    children_size.y = children_size.y.max(child_size.y);
                }
            }
        }
        let gaps = children.len().saturating_sub(1) as f32 * nonnegative(style.gap);
        match style.layout {
            Layout::Row => children_size.x += gaps,
            Layout::Column => children_size.y += gaps,
            Layout::Overlay => {}
        }
        content.x = content.x.max(children_size.x) + padding.x;
        content.y = content.y.max(children_size.y) + padding.y;
        Vec2::new(
            resolve(style.width, available.x, content.x),
            resolve(style.height, available.y, content.y),
        )
    }

    fn place(&mut self, id: UiId, bounds: Rect, measure: &mut dyn TextMeasure) {
        self.nodes.get_mut(&id).unwrap().bounds = bounds;
        let style = self.nodes[&id].style.clone();
        let inner = style.padding.inset(bounds);
        let children = self.children(Some(id));
        let mut visible = vec![];
        for child in children {
            if !style.visible || !self.nodes[&child].style.visible {
                self.place(child, Rect::from_min_size(inner.min, Vec2::ZERO), measure);
            } else {
                visible.push(child);
            }
        }
        if style.layout == Layout::Overlay {
            for child in visible {
                let size = self.intrinsic(child, inner.size(), measure);
                let child_style = &self.nodes[&child].style;
                let min = overlay_min(inner, size, child_style.anchor, child_style.offset);
                self.place(child, Rect::from_min_size(min, size), measure);
            }
            return;
        }
        let row = style.layout == Layout::Row;
        let available = if row { inner.width() } else { inner.height() };
        let count = visible.len();
        let mut sizes: Vec<_> = visible
            .iter()
            .map(|child| self.intrinsic(*child, inner.size(), measure))
            .collect();
        let fill: Vec<_> = visible
            .iter()
            .map(|child| {
                matches!(
                    if row {
                        self.nodes[child].style.width
                    } else {
                        self.nodes[child].style.height
                    },
                    Length::Fill
                )
            })
            .collect();
        let fill_count = fill.iter().filter(|value| **value).count();
        let base_gap = nonnegative(style.gap);
        let fixed: f32 = sizes
            .iter()
            .zip(&fill)
            .filter(|(_, fill)| !**fill)
            .map(|(size, _)| if row { size.x } else { size.y })
            .sum();
        let remaining = (available - fixed - count.saturating_sub(1) as f32 * base_gap).max(0.0);
        if fill_count > 0 {
            for (size, fill) in sizes.iter_mut().zip(&fill) {
                if *fill {
                    if row {
                        size.x = remaining / fill_count as f32;
                    } else {
                        size.y = remaining / fill_count as f32;
                    }
                }
            }
        }
        // Re-measure auto height at the resolved row width (CJK wrap included).
        if row {
            for (child, size) in visible.iter().zip(&mut sizes) {
                if self.nodes[child].style.height == Length::Auto {
                    size.y = self
                        .intrinsic(*child, Vec2::new(size.x, inner.height()), measure)
                        .y;
                }
            }
        }
        let used: f32 = sizes
            .iter()
            .map(|size| if row { size.x } else { size.y })
            .sum::<f32>()
            + count.saturating_sub(1) as f32 * base_gap;
        let slack = (available - used).max(0.0);
        let mut cursor = match style.justify {
            Justify::Center => slack * 0.5,
            Justify::End => slack,
            _ => 0.0,
        };
        let gap = if style.justify == Justify::SpaceBetween && count > 1 {
            base_gap + slack / (count - 1) as f32
        } else {
            base_gap
        };
        for (child, size) in visible.into_iter().zip(sizes) {
            let cross = if row {
                inner.height() - size.y
            } else {
                inner.width() - size.x
            };
            let cross = match style.align {
                Align::Start => 0.0,
                Align::Center => cross * 0.5,
                Align::End => cross,
            };
            let offset = self.nodes[&child].style.offset;
            let min = inner.min
                + if row {
                    Vec2::new(cursor, cross)
                } else {
                    Vec2::new(cross, cursor)
                }
                + offset;
            self.place(child, Rect::from_min_size(min, size), measure);
            cursor += if row { size.x } else { size.y };
            cursor += gap;
        }
    }

    fn global_transform(&self, id: UiId) -> Affine2 {
        let node = &self.nodes[&id];
        let parent = node
            .parent
            .map_or(Affine2::IDENTITY, |parent| self.global_transform(parent));
        parent.then_child(node.transform.affine(node.bounds.center()))
    }

    fn clips(&self, id: UiId) -> Vec<Clip> {
        let node = &self.nodes[&id];
        let mut clips = node.parent.map_or_else(
            || {
                vec![Clip {
                    rect: self.viewport,
                    transform: Affine2::IDENTITY,
                }]
            },
            |parent| self.clips(parent),
        );
        if node.style.clip {
            clips.push(Clip {
                rect: node.bounds,
                transform: self.global_transform(id),
            });
        }
        clips
    }

    fn visible(&self, id: UiId) -> bool {
        self.nodes.get(&id).is_some_and(|node| {
            node.style.visible && node.parent.is_none_or(|parent| self.visible(parent))
        })
    }

    fn opacity(&self, id: UiId) -> f32 {
        let node = &self.nodes[&id];
        let opacity = if node.transform.opacity.is_finite() {
            node.transform.opacity.clamp(0.0, 1.0)
        } else {
            0.0
        };
        opacity * node.parent.map_or(1.0, |parent| self.opacity(parent))
    }

    fn interactable(&self, id: UiId) -> bool {
        self.nodes.get(&id).is_some_and(|node| {
            node.style.visible
                && node.style.enabled
                && self.opacity(id) > 0.0
                && node.parent.is_none_or(|parent| self.interactable(parent))
        })
    }

    fn can_focus(&self, id: UiId) -> bool {
        self.nodes.get(&id).is_some_and(|node| {
            node.style.focusable && node.style.interactive && self.interactable(id)
        })
    }

    fn reconcile_input(&mut self) {
        self.hover = self.hover.filter(|id| self.interactable(*id));
        self.captured = self.captured.filter(|id| self.interactable(*id));
        self.focus = self.focus.filter(|id| self.can_focus(*id));
    }
}

fn nonnegative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

fn resolve(length: Length, available: f32, content: f32) -> f32 {
    match length {
        Length::Px(value) => nonnegative(value),
        Length::Fill => nonnegative(available),
        Length::Auto => nonnegative(content),
    }
}

fn overlay_min(parent: Rect, size: Vec2, anchor: Vec2, offset: Vec2) -> Vec2 {
    parent.min
        + Vec2::new(
            (parent.width() - size.x) * anchor.x.clamp(0.0, 1.0),
            (parent.height() - size.y) * anchor.y.clamp(0.0, 1.0),
        )
        + offset
}

#[cfg(test)]
mod tests;
