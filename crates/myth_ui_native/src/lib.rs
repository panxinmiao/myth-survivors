//! Retained UI foundation incubated for Myth.
//!
//! This crate owns layout, visual transforms, interaction and a renderer-neutral
//! paint stream. It does not own a window, GPU, font rasterizer, gameplay state,
//! sound device or clock. In particular, animating a visual transform never
//! changes a node's measured text or layout rectangle.
//!
//! `myth_ui_native` is an incubation name. The existing RPG `myth_ui` package is
//! an egui widget kit; the two must be consolidated deliberately before this
//! package becomes the engine's canonical UI API.

mod geometry;
mod motion;
mod tree;

pub use geometry::{Affine2, Rect, Vec2};
pub use motion::{Approach, Easing, Tween};
pub use tree::{
    Activation, Align, Clip, Color, Edges, FontId, Justify, Layout, Length, Paint, PaintItem,
    PaintList, PointerFrame, Stroke, Style, TextMeasure, TextureId, TreeError, UiEvent, UiId,
    UiTree, VisualTransform,
};
