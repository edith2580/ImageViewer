//! RGBA 이미지를 GPU 텍스처로 올린다. GPU 의 최대 텍스처 크기를 넘는 큰 이미지는 타일로 나눈다.
//! 픽셀 변환(`ColorImage` 만들기)은 작업 스레드에서 미리 해 두고, UI 스레드는 올리기만 한다.

use crate::transition::Ring;
use egui::{Color32, ColorImage, Context, Pos2, Rect, TextureHandle, TextureOptions, pos2};
use iv_decode::RgbaImage;

/// 타일 한 변의 최대 크기. 대부분의 GPU 가 지원하는 크기로 잡는다.
pub const TILE_SIZE: u32 = 4096;

/// 텍스처로 올릴 준비가 된 이미지 (타일들).
pub struct PreparedImage {
    pub width: u32,
    pub height: u32,
    tiles: Vec<(u32, u32, ColorImage)>,
}

impl PreparedImage {
    pub fn from_rgba(image: &RgbaImage) -> Self {
        let (width, height) = image.dimensions();
        let mut tiles = Vec::new();
        let mut y = 0;
        while y < height.max(1) {
            let th = TILE_SIZE.min(height - y);
            let mut x = 0;
            while x < width.max(1) {
                let tw = TILE_SIZE.min(width - x);
                tiles.push((x, y, tile(image, x, y, tw, th)));
                x += TILE_SIZE;
            }
            y += TILE_SIZE;
        }
        Self {
            width,
            height,
            tiles,
        }
    }

    pub fn upload(self, ctx: &Context, name: &str, options: TextureOptions) -> TiledTexture {
        let tiles = self
            .tiles
            .into_iter()
            .map(|(x, y, image)| {
                let (w, h) = (image.resolution()[0] as u32, image.resolution()[1] as u32);
                Tile {
                    x,
                    y,
                    w,
                    h,
                    handle: ctx.load_texture(name, image, options),
                }
            })
            .collect();
        TiledTexture {
            width: self.width,
            height: self.height,
            tiles,
        }
    }
}

fn tile(image: &RgbaImage, x: u32, y: u32, w: u32, h: u32) -> ColorImage {
    let stride = image.width() as usize * 4;
    let raw = image.as_raw();
    let mut pixels = Vec::with_capacity(w as usize * h as usize);
    for row in y..y + h {
        let start = row as usize * stride + x as usize * 4;
        let line = &raw[start..start + w as usize * 4];
        pixels.extend(
            line.as_chunks::<4>()
                .0
                .iter()
                .map(|&[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a)),
        );
    }
    ColorImage::new([w as usize, h as usize], pixels)
}

#[derive(Clone)]
struct Tile {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    handle: TextureHandle,
}

/// GPU 에 올린 이미지. 놓으면 텍스처도 해제된다 (복제본은 같은 텍스처를 함께 쓴다).
#[derive(Clone)]
pub struct TiledTexture {
    pub width: u32,
    pub height: u32,
    tiles: Vec<Tile>,
}

impl TiledTexture {
    /// 이미지 전체를 `rect` 에 맞춰 그린다.
    pub fn paint(&self, painter: &egui::Painter, rect: Rect, tint: Color32) {
        if self.width == 0 || self.height == 0 {
            return;
        }
        let sx = rect.width() / self.width as f32;
        let sy = rect.height() / self.height as f32;
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        for t in &self.tiles {
            let min = pos2(rect.min.x + t.x as f32 * sx, rect.min.y + t.y as f32 * sy);
            let max = pos2(
                rect.min.x + (t.x + t.w) as f32 * sx,
                rect.min.y + (t.y + t.h) as f32 * sy,
            );
            painter.image(t.handle.id(), Rect::from_min_max(min, max), uv, tint);
        }
    }

    /// `paint` 와 같되, 고리 `ring` 안쪽만 그린다.
    pub fn paint_ring(&self, painter: &egui::Painter, rect: Rect, tint: Color32, ring: Ring) {
        if self.width == 0 || self.height == 0 {
            return;
        }
        let sx = rect.width() / self.width as f32;
        let sy = rect.height() / self.height as f32;
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        for t in &self.tiles {
            let min = pos2(rect.min.x + t.x as f32 * sx, rect.min.y + t.y as f32 * sy);
            let max = pos2(
                rect.min.x + (t.x + t.w) as f32 * sx,
                rect.min.y + (t.y + t.h) as f32 * sy,
            );
            paint_in_ring(
                painter,
                t.handle.id(),
                Rect::from_min_max(min, max),
                uv,
                tint,
                ring,
            );
        }
    }
}

/// 텍스처의 `uv` 부분을 `rect` 에 그리되, 고리(안쪽 원 ~ 바깥 원 사이) 안만 그린다.
/// 고리를 잘게 나눈 사다리꼴(삼각형 두 개) 메시에 텍스처 좌표를 붙이고, `rect` 바깥은 잘라 낸다.
pub fn paint_in_ring(
    painter: &egui::Painter,
    texture: egui::TextureId,
    rect: Rect,
    uv: Rect,
    tint: Color32,
    ring: Ring,
) {
    const SEGMENTS: u32 = 128;
    let inner = ring.inner.max(0.0);
    if ring.outer <= inner || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let to_uv = |p: Pos2| {
        pos2(
            uv.min.x + (p.x - rect.min.x) / rect.width() * uv.width(),
            uv.min.y + (p.y - rect.min.y) / rect.height() * uv.height(),
        )
    };
    let vertex = |pos: Pos2| egui::epaint::Vertex {
        pos,
        uv: to_uv(pos),
        color: tint,
    };
    let mut mesh = egui::Mesh::with_texture(texture);
    for i in 0..=SEGMENTS {
        let angle = i as f32 / SEGMENTS as f32 * std::f32::consts::TAU;
        let d = egui::vec2(angle.cos(), angle.sin());
        mesh.vertices.push(vertex(ring.center + d * inner));
        mesh.vertices.push(vertex(ring.center + d * ring.outer));
    }
    for i in 0..SEGMENTS {
        let (a, b, c, d) = (2 * i, 2 * i + 1, 2 * i + 2, 2 * i + 3);
        mesh.add_triangle(a, b, d);
        if inner > 0.0 {
            mesh.add_triangle(a, d, c);
        }
    }
    painter
        .with_clip_rect(painter.clip_rect().intersect(rect))
        .add(egui::Shape::mesh(mesh));
}

/// 배율에 맞는 텍스처 필터. 축소는 밉맵으로 부드럽게, 크게 확대하면 픽셀이 보이도록 한다.
pub fn texture_options(scale: f64) -> TextureOptions {
    if scale >= 3.0 {
        TextureOptions {
            magnification: egui::TextureFilter::Nearest,
            ..TextureOptions::LINEAR
        }
    } else {
        TextureOptions {
            mipmap_mode: Some(egui::TextureFilter::Linear),
            ..TextureOptions::LINEAR
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_large_images_into_tiles() {
        let image = RgbaImage::from_pixel(TILE_SIZE + 10, 20, image::Rgba([10, 20, 30, 255]));
        let prepared = PreparedImage::from_rgba(&image);
        assert_eq!(prepared.tiles.len(), 2);
        assert_eq!(prepared.tiles[0].2.resolution(), [TILE_SIZE as usize, 20]);
        assert_eq!(prepared.tiles[1].0, TILE_SIZE);
        assert_eq!(prepared.tiles[1].2.resolution(), [10, 20]);
        assert_eq!(
            prepared.tiles[1].2.pixels()[0],
            Color32::from_rgb(10, 20, 30)
        );
    }

    #[test]
    fn small_image_is_one_tile() {
        let image = RgbaImage::new(3, 2);
        let prepared = PreparedImage::from_rgba(&image);
        assert_eq!(prepared.tiles.len(), 1);
        assert_eq!(prepared.tiles[0].2.pixels().len(), 6);
    }
}
