//! 每个应用的主题封面：由 Rune 的渐变、圆环与色块实时组合，不依赖位图资源。
//! 坐标系以「容器右边缘 / 顶部」为锚点，因此在卡片、Hero 和缩略图上都能自然裁切。

use appdock_core::{AppItem, Pattern};
use rune::tok::TextStyle;
use rune::{Color, El, SurfaceFit, el, icon, text};

use crate::icons::{self};
use crate::theme::{self, a, hex, white};

fn at_box(content: El, cx: f32, cy: f32, w: f32, h: f32) -> El {
    content
        .size(w, h)
        .pin(None, Some(cy - h * 0.5), Some(cx - w * 0.5), None)
}

fn disc_at(cx: f32, cy: f32, r: f32, color: Color) -> El {
    at_box(el().radius(r).fill(color), cx, cy, r * 2.0, r * 2.0)
}

fn ring_at(cx: f32, cy: f32, r: f32, width: f32, color: Color) -> El {
    at_box(
        el().radius(r).border(width, color),
        cx,
        cy,
        r * 2.0,
        r * 2.0,
    )
}

fn glow_at(cx: f32, cy: f32, r: f32, color: Color) -> El {
    let stops = [
        (0.0, color.alpha(0.92)),
        (0.42, color.alpha(0.28)),
        (1.0, color.alpha(0.0)),
    ];
    at_box(
        el().radial_gradient([0.5, 0.5], r, stops),
        cx,
        cy,
        r * 2.0,
        r * 2.0,
    )
}

fn pill_at(cx: f32, cy: f32, w: f32, h: f32, angle: f32, color: Color) -> El {
    at_box(el().radius(h * 0.5).fill(color).rotate(angle), cx, cy, w, h)
}

fn bar_at(cx: f32, cy: f32, w: f32, h: f32, color: Color) -> El {
    at_box(el().fill(color), cx, cy, w, h)
}

fn tile_at(cx: f32, cy: f32, w: f32, h: f32, radius: f32, angle: f32, c1: Color, c2: Color) -> El {
    at_box(
        el().radius(radius)
            .fill(c1)
            .linear_gradient(0.8, [(0.0, c1), (1.0, c2)])
            .rotate(angle),
        cx,
        cy,
        w,
        h,
    )
}

/// 生成封面装饰层（按从底到顶的绘制顺序）。调用方负责先铺渐变底色并 `clip_rounded`。
pub fn art_layers(app: &AppItem, height: f32, detail: bool) -> Vec<El> {
    let s = (height / 140.0).max(0.2);
    let p = &app.art;
    let cy = height * 0.5;
    let cx0 = 96.0 * s;
    let g1 = hex(p.g1);
    let g2 = hex(p.g2);
    let g3 = hex(p.g3);
    let line = hex(p.line);

    let mut layers: Vec<El> = Vec::new();
    // 两层大范围的柔光
    layers.push(glow_at(cx0, cy, 150.0 * s, g1.alpha(0.52)));
    layers.push(glow_at(
        cx0 - 70.0 * s,
        cy + 88.0 * s,
        95.0 * s,
        g2.alpha(0.32),
    ));

    if !detail {
        return layers;
    }

    match app.pattern {
        Pattern::Rings => {
            layers.push(glow_at(cx0, cy, 118.0 * s, g1));
            for (r, w, alpha) in [
                (128.0, 1.0, 0.18),
                (104.0, 1.0, 0.26),
                (78.0, 1.4, 0.38),
                (56.0, 1.4, 0.46),
                (36.0, 1.2, 0.4),
            ] {
                layers.push(ring_at(cx0, cy, r * s, w, line.alpha(alpha)));
            }
            layers.push(ring_at(cx0, cy, 88.0 * s, 3.4 * s, g1.alpha(0.68)));
            layers.push(ring_at(cx0, cy, 104.0 * s, 2.0 * s, g2.alpha(0.5)));
            layers.push(disc_at(cx0, cy, 14.0 * s, g1.alpha(0.35)));
            layers.push(glow_at(cx0 - 64.0 * s, cy - 56.0 * s, 11.0 * s, white(0.8)));
            layers.push(disc_at(cx0 - 64.0 * s, cy - 56.0 * s, 4.6 * s, white(0.95)));
            layers.push(pill_at(
                cx0 - 130.0 * s,
                cy - 60.0 * s,
                200.0 * s,
                2.0 * s,
                -0.48,
                g1.alpha(0.10),
            ));
            layers.push(pill_at(
                cx0 - 36.0 * s,
                cy + 30.0 * s,
                230.0 * s,
                1.6 * s,
                -0.48,
                line.alpha(0.12),
            ));
        }
        Pattern::Grid => {
            layers.push(glow_at(cx0, cy - 2.0 * s, 105.0 * s, g1.alpha(0.9)));
            layers.push(disc_at(cx0, cy - 2.0 * s, 31.0 * s, g1.alpha(0.88)));
            layers.push(ring_at(
                cx0,
                cy - 2.0 * s,
                46.0 * s,
                1.3 * s,
                line.alpha(0.34),
            ));
            // 透视地平线：由宽到窄的横线
            for i in 0..5 {
                let w = (156.0 - i as f32 * 22.0) * s;
                layers.push(bar_at(
                    cx0,
                    cy + (18.0 + i as f32 * 13.0) * s,
                    w,
                    1.2 * s,
                    line.alpha(0.24 - i as f32 * 0.03),
                ));
            }
            for i in 0..4 {
                let dx = (i as f32 - 1.5) * 26.0 * s;
                layers.push(pill_at(
                    cx0 + dx * 0.5,
                    cy + 46.0 * s,
                    1.2 * s,
                    54.0 * s,
                    -dx * 0.006,
                    line.alpha(0.16),
                ));
            }
            // 漂浮的代码窗口
            let win = el()
                .size(60.0 * s, 40.0 * s)
                .radius(7.0 * s)
                .fill(hex(p.bg1).alpha(0.5))
                .border(1.2 * s, line.alpha(0.42))
                .rotate(0.14)
                .child(el().size(7.0 * s, 7.0 * s).radius(3.5 * s).fill(g1).pin(
                    Some(10.0 * s),
                    Some(10.0 * s),
                    None,
                    None,
                ))
                .child(
                    el().w(26.0 * s)
                        .h(3.0 * s)
                        .radius(1.5 * s)
                        .fill(line.alpha(0.45))
                        .pin(Some(10.0 * s), Some(24.0 * s), None, None),
                )
                .child(
                    el().w(38.0 * s)
                        .h(3.0 * s)
                        .radius(1.5 * s)
                        .fill(g1.alpha(0.45))
                        .pin(Some(10.0 * s), Some(30.0 * s), None, None),
                );
            layers.push(at_box(
                win,
                cx0 - 54.0 * s,
                cy - 54.0 * s,
                60.0 * s,
                40.0 * s,
            ));
        }
        Pattern::Waves => {
            layers.push(pill_at(
                cx0 + 8.0 * s,
                cy + 34.0 * s,
                180.0 * s,
                34.0 * s,
                -0.16,
                g1.alpha(0.16),
            ));
            layers.push(pill_at(
                cx0 - 16.0 * s,
                cy + 46.0 * s,
                150.0 * s,
                26.0 * s,
                0.14,
                g2.alpha(0.22),
            ));
            layers.push(pill_at(
                cx0 + 26.0 * s,
                cy + 58.0 * s,
                122.0 * s,
                18.0 * s,
                -0.1,
                g1.alpha(0.24),
            ));
            layers.push(ring_at(
                cx0 - 10.0 * s,
                cy - 30.0 * s,
                30.0 * s,
                1.4 * s,
                line.alpha(0.38),
            ));
            layers.push(ring_at(
                cx0 + 38.0 * s,
                cy - 48.0 * s,
                12.0 * s,
                1.2 * s,
                line.alpha(0.32),
            ));
            layers.push(pill_at(
                cx0 + 6.0 * s,
                cy - 4.0 * s,
                150.0 * s,
                1.6 * s,
                -0.32,
                line.alpha(0.34),
            ));
            layers.push(pill_at(
                cx0 - 24.0 * s,
                cy + 8.0 * s,
                118.0 * s,
                1.4 * s,
                -0.2,
                g1.alpha(0.35),
            ));
        }
        Pattern::Vinyl => {
            layers.push(glow_at(cx0, cy, 116.0 * s, g1));
            layers.push(disc_at(cx0, cy, 58.0 * s, hex(0x170a0d)));
            layers.push(ring_at(cx0, cy, 58.0 * s, 1.5 * s, g1.alpha(0.38)));
            for r in [49.0, 43.0, 37.0, 31.0] {
                layers.push(ring_at(cx0, cy, r * s, 1.0, white(0.09)));
            }
            layers.push(ring_at(cx0, cy, 47.0 * s, 2.6 * s, g1.alpha(0.6)));
            layers.push(disc_at(
                cx0,
                cy,
                21.0 * s,
                theme::mix(g1, g2, 0.45).alpha(0.95),
            ));
            layers.push(disc_at(cx0, cy, 5.5 * s, hex(0x150709)));
            layers.push(disc_at(cx0, cy, 2.2 * s, line.alpha(0.8)));
            layers.push(disc_at(cx0 - 18.0 * s, cy - 18.0 * s, 2.2 * s, white(0.18)));
            for i in 0..3 {
                let r = (66.0 + i as f32 * 9.0) * s;
                let ang: f32 = 2.5;
                let bx = cx0 + r * ang.cos() * 0.4;
                let by = cy + r * ang.sin() * 0.6;
                layers.push(ring_at(
                    bx,
                    by,
                    r,
                    1.6 * s,
                    g1.alpha(0.22 - i as f32 * 0.05),
                ));
            }
        }
        Pattern::Bars => {
            layers.push(glow_at(cx0, cy + 18.0 * s, 104.0 * s, g1.alpha(0.8)));
            layers.push(bar_at(
                cx0,
                cy + 34.0 * s,
                172.0 * s,
                1.4 * s,
                line.alpha(0.34),
            ));
            let heights = [
                30.0, 58.0, 44.0, 86.0, 64.0, 102.0, 52.0, 78.0, 36.0, 62.0, 30.0,
            ];
            for (i, h) in heights.iter().enumerate() {
                let bx = cx0 + 6.0 * s + (i as f32 - 5.0) * 14.0 * s;
                let bh = h * s;
                let top = cy + 33.0 * s - bh;
                let hot = i == 5 || i == 3;
                let color = if hot {
                    white(0.92)
                } else {
                    g1.alpha(0.55 + (i % 3) as f32 * 0.14)
                };
                let bar = el().w(4.2 * s).h(bh).radius(2.1 * s).fill(color).pin(
                    None,
                    Some(top),
                    Some(bx - 2.1 * s),
                    None,
                );
                layers.push(bar);
                if i == 5 {
                    layers.push(glow_at(bx, top + bh * 0.5, 18.0 * s, g1.alpha(0.5)));
                }
            }
            layers.push(pill_at(
                cx0 + 52.0 * s,
                cy - 6.0 * s,
                2.2 * s,
                74.0 * s,
                0.0,
                white(0.75),
            ));
            layers.push(pill_at(
                cx0 + 52.0 * s,
                cy - 48.0 * s,
                10.0 * s,
                8.0 * s,
                0.0,
                white(0.85),
            ));
            layers.push(bar_at(
                cx0,
                cy + 58.0 * s,
                164.0 * s,
                2.4 * s,
                line.alpha(0.14),
            ));
        }
        Pattern::Spotlight => {
            layers.push(glow_at(cx0, cy, 110.0 * s, g1.alpha(0.55)));
            layers.push(pill_at(
                cx0 - 96.0 * s,
                cy - 64.0 * s,
                160.0 * s,
                12.0 * s,
                0.7,
                g1.alpha(0.1),
            ));
            layers.push(ring_at(cx0, cy, 58.0 * s, 1.5 * s, line.alpha(0.36)));
            layers.push(ring_at(cx0, cy, 78.0 * s, 1.0 * s, line.alpha(0.18)));
            let play = icon(&icons::PLAY, 112.0 * s).color(g1.alpha(0.92));
            layers.push(at_box(play, cx0, cy, 112.0 * s, 112.0 * s));
            layers.push(glow_at(cx0, cy, 56.0 * s, g2.alpha(0.28)));
            layers.push(tile_at(
                cx0 - 38.0 * s,
                cy - 54.0 * s,
                26.0 * s,
                26.0 * s,
                7.0 * s,
                -0.35,
                hex(p.bg1).alpha(0.35),
                hex(p.bg2).alpha(0.35),
            ));
            layers.push(ring_at(
                cx0 + 20.0 * s,
                cy + 50.0 * s,
                14.0 * s,
                1.4 * s,
                g1.alpha(0.4),
            ));
        }
        Pattern::Aperture => {
            layers.push(glow_at(cx0, cy, 110.0 * s, g1.alpha(0.75)));
            layers.push(ring_at(cx0, cy, 58.0 * s, 1.4 * s, line.alpha(0.38)));
            for i in 0..6 {
                let ang = i as f32 * std::f32::consts::TAU / 6.0 + 0.2;
                let (sin, cos) = ang.sin_cos();
                let px = cx0 + cos * 26.0 * s;
                let py = cy + sin * 26.0 * s;
                let fill = if i % 2 == 0 {
                    g1.alpha(0.22)
                } else {
                    g2.alpha(0.22)
                };
                let petal = el()
                    .size(48.0 * s, 18.0 * s)
                    .radius(9.0 * s)
                    .fill(fill)
                    .border(1.0 * s, line.alpha(0.35))
                    .rotate(ang);
                layers.push(at_box(petal, px, py, 48.0 * s, 18.0 * s));
            }
            layers.push(disc_at(cx0, cy, 15.0 * s, hex(p.bg1).alpha(0.7)));
            layers.push(ring_at(cx0, cy, 15.0 * s, 1.4 * s, line.alpha(0.55)));
            layers.push(disc_at(cx0, cy, 5.0 * s, g1.alpha(0.95)));
        }
        Pattern::Stack => {
            layers.push(glow_at(cx0, cy + 8.0 * s, 108.0 * s, g1.alpha(0.6)));
            let c1 = hex(p.g1).alpha(0.92);
            let c2 = hex(p.g2).alpha(0.82);
            for (row, count) in [(0usize, 3usize), (1, 2)] {
                for i in 0..count {
                    let bx = cx0 + (i as f32 - (count as f32 - 1.0) * 0.5) * 24.0 * s;
                    let by = cy + (9.0 - row as f32 * 18.0) * s;
                    layers.push(tile_at(bx, by, 21.0 * s, 16.0 * s, 4.0 * s, 0.0, c1, c2));
                }
            }
            layers.push(tile_at(
                cx0 + 54.0 * s,
                cy - 24.0 * s,
                17.0 * s,
                13.0 * s,
                3.5 * s,
                0.22,
                c1.alpha(0.65),
                c2.alpha(0.55),
            ));
            layers.push(pill_at(
                cx0,
                cy + 34.0 * s,
                128.0 * s,
                2.0 * s,
                0.0,
                line.alpha(0.35),
            ));
            layers.push(pill_at(
                cx0 - 4.0 * s,
                cy + 42.0 * s,
                96.0 * s,
                1.6 * s,
                0.08,
                g2.alpha(0.32),
            ));
        }
        Pattern::Branch => {
            layers.push(glow_at(cx0, cy, 110.0 * s, g1.alpha(0.62)));
            layers.push(pill_at(
                cx0 - 30.0 * s,
                cy,
                4.6 * s,
                86.0 * s,
                0.0,
                g1.alpha(0.82),
            ));
            layers.push(pill_at(
                cx0 - 2.0 * s,
                cy - 8.0 * s,
                72.0 * s,
                4.0 * s,
                -0.62,
                g2.alpha(0.82),
            ));
            layers.push(pill_at(
                cx0 + 4.0 * s,
                cy + 16.0 * s,
                78.0 * s,
                3.0 * s,
                0.32,
                line.alpha(0.5),
            ));
            layers.push(pill_at(
                cx0 - 34.0 * s,
                cy - 34.0 * s,
                4.2 * s,
                40.0 * s,
                0.0,
                g1.alpha(0.35),
            ));
            let node = |cx: f32, cy: f32, r: f32, c: Color| -> El {
                at_box(
                    el().radius(r)
                        .fill(hex(0x1a0d0a))
                        .border(2.4 * s, c)
                        .center()
                        .child(
                            el().size(r * 0.7, r * 0.7)
                                .radius(r * 0.35)
                                .fill(c.alpha(0.9)),
                        ),
                    cx,
                    cy,
                    r * 2.0,
                    r * 2.0,
                )
            };
            layers.push(node(cx0 - 30.0 * s, cy - 34.0 * s, 6.4 * s, g1));
            layers.push(node(cx0 - 30.0 * s, cy + 2.0 * s, 7.0 * s, g1));
            layers.push(node(cx0 - 30.0 * s, cy + 36.0 * s, 6.0 * s, g2));
            layers.push(node(cx0 + 16.0 * s, cy - 16.0 * s, 6.8 * s, g2));
            layers.push(node(cx0 + 44.0 * s, cy - 32.0 * s, 5.2 * s, g1));
            layers.push(node(cx0 + 20.0 * s, cy + 24.0 * s, 4.6 * s, line));
        }
        Pattern::Blocks => {
            layers.push(glow_at(cx0, cy - 4.0 * s, 115.0 * s, g1.alpha(0.55)));
            layers.push(tile_at(
                cx0,
                cy - 4.0 * s,
                52.0 * s,
                52.0 * s,
                12.0 * s,
                0.18,
                g1.alpha(0.9),
                g2.alpha(0.38),
            ));
            layers.push(tile_at(
                cx0 + 50.0 * s,
                cy + 24.0 * s,
                28.0 * s,
                28.0 * s,
                8.0 * s,
                -0.28,
                g1.alpha(0.62),
                g2.alpha(0.45),
            ));
            layers.push(tile_at(
                cx0 - 46.0 * s,
                cy + 28.0 * s,
                22.0 * s,
                22.0 * s,
                6.0 * s,
                0.5,
                g1.alpha(0.5),
                g2.alpha(0.32),
            ));
            layers.push(tile_at(
                cx0 - 38.0 * s,
                cy - 36.0 * s,
                17.0 * s,
                17.0 * s,
                5.0 * s,
                -0.42,
                g1.alpha(0.5),
                g2.alpha(0.3),
            ));
            layers.push(tile_at(
                cx0 + 22.0 * s,
                cy - 46.0 * s,
                13.0 * s,
                13.0 * s,
                4.0 * s,
                0.3,
                line.alpha(0.35),
                g2.alpha(0.35),
            ));
            layers.push(pill_at(
                cx0,
                cy + 60.0 * s,
                110.0 * s,
                3.0 * s,
                0.0,
                hex(0x000000).alpha(0.28),
            ));
        }
        Pattern::Brush => {
            layers.push(glow_at(cx0, cy, 112.0 * s, g1.alpha(0.72)));
            layers.push(pill_at(
                cx0 + 4.0 * s,
                cy,
                168.0 * s,
                34.0 * s,
                -0.42,
                g1.alpha(0.6),
            ));
            layers.push(pill_at(
                cx0 - 12.0 * s,
                cy + 22.0 * s,
                124.0 * s,
                20.0 * s,
                -0.32,
                g2.alpha(0.6),
            ));
            layers.push(pill_at(
                cx0 - 10.0 * s,
                cy - 44.0 * s,
                94.0 * s,
                8.0 * s,
                -0.46,
                g1.alpha(0.45),
            ));
            layers.push(pill_at(
                cx0 + 18.0 * s,
                cy + 2.0 * s,
                100.0 * s,
                2.6 * s,
                -0.36,
                line.alpha(0.7),
            ));
            for (dx, dy, r, c) in [
                (54.0, 34.0, 8.0, g2),
                (38.0, 44.0, 4.0, g1),
                (-52.0, 26.0, 6.0, g2),
                (-30.0, -30.0, 5.0, g1),
                (66.0, -18.0, 3.5, g1),
            ] {
                layers.push(disc_at(cx0 + dx * s, cy + dy * s, r * s, c.alpha(0.55)));
            }
        }
        Pattern::Orbit => {
            layers.push(glow_at(cx0, cy, 118.0 * s, g1.alpha(0.72)));
            layers.push(tile_at(
                cx0,
                cy,
                80.0 * s,
                80.0 * s,
                40.0 * s,
                0.0,
                g1.alpha(0.95),
                g2.alpha(0.92),
            ));
            layers.push(disc_at(cx0 + 12.0 * s, cy - 14.0 * s, 13.0 * s, white(0.2)));
            layers.push(ring_at(cx0, cy, 60.0 * s, 5.2 * s, g1.alpha(0.85)));
            layers.push(ring_at(cx0, cy, 72.0 * s, 5.2 * s, g2.alpha(0.82)));
            layers.push(ring_at(cx0, cy, 84.0 * s, 4.2 * s, g3.alpha(0.82)));
            layers.push(ring_at(cx0, cy, 50.0 * s, 1.0 * s, line.alpha(0.24)));
        }
        Pattern::Bubbles => {
            layers.push(glow_at(cx0, cy, 115.0 * s, g1.alpha(0.55)));
            let bubble = |cx: f32, cy: f32, r: f32, dots: usize| -> El {
                let mut b = el()
                    .radius(r)
                    .fill(g1.alpha(0.18))
                    .border(1.8 * s, line.alpha(0.62))
                    .clip_rounded(r)
                    .center()
                    .gap(r * 0.16)
                    .child(
                        el().size(r * 0.66, r * 0.66)
                            .radius(r * 0.33)
                            .fill(white(0.11))
                            .pin(Some(r * 0.24), Some(r * 0.22), None, None),
                    );
                for _ in 0..dots {
                    b = b.child(
                        el().size(r * 0.16, r * 0.16)
                            .radius(r * 0.08)
                            .fill(line.alpha(0.85))
                            .mt(r * 0.55),
                    );
                }
                at_box(b, cx, cy, r * 2.0, r * 2.0)
            };
            layers.push(bubble(cx0, cy - 4.0 * s, 46.0 * s, 3));
            layers.push(bubble(cx0 + 54.0 * s, cy + 30.0 * s, 26.0 * s, 2));
            layers.push(bubble(cx0 - 52.0 * s, cy - 32.0 * s, 16.0 * s, 0));
            layers.push(ring_at(
                cx0 - 58.0 * s,
                cy + 42.0 * s,
                8.0 * s,
                1.3 * s,
                line.alpha(0.35),
            ));
            layers.push(disc_at(
                cx0 + 66.0 * s,
                cy - 42.0 * s,
                4.0 * s,
                g2.alpha(0.45),
            ));
        }
        Pattern::Prism => {
            layers.push(glow_at(cx0, cy, 116.0 * s, g1.alpha(0.58)));
            for i in 0..7 {
                let bx = cx0 + (66.0 - i as f32 * 19.0) * s;
                let color = if i % 3 == 0 { g2 } else { g1 };
                let alpha = 0.12 + (i % 4) as f32 * 0.06 + if i > 3 { 0.08 } else { 0.0 };
                layers.push(pill_at(
                    bx,
                    cy,
                    13.0 * s,
                    138.0 * s,
                    -0.46,
                    color.alpha(alpha),
                ));
                if i % 3 == 1 {
                    layers.push(pill_at(
                        bx + 4.0 * s,
                        cy,
                        1.8 * s,
                        138.0 * s,
                        -0.46,
                        line.alpha(0.32),
                    ));
                }
            }
            layers.push(at_box(
                el().size(50.0 * s, 50.0 * s)
                    .radius(10.0 * s)
                    .fill(hex(p.bg1).alpha(0.38))
                    .border(1.5 * s, line.alpha(0.5))
                    .rotate(std::f32::consts::FRAC_PI_4),
                cx0,
                cy,
                50.0 * s,
                50.0 * s,
            ));
            layers.push(glow_at(cx0, cy, 26.0 * s, g1.alpha(0.35)));
        }
    }

    layers
}

/// 封面背景层：用真实图标本身作为大尺寸品牌图形（叠在由图标主色派生的深色渐变上）；
/// 没有真实图标时返回空，仅保留渐变底色。
pub fn cover_layers(s: &crate::AppState, app: &AppItem, height: f32, detail: bool) -> Vec<El> {
    if let Some(pixels) = s.icon_pixels(app) {
        let size = height * if detail { 0.70 } else { 0.84 };
        let margin = if detail { height * 0.13 } else { height * 0.10 };
        return vec![
            el().pin(None, Some(margin), Some(margin), None)
                .size(size, size)
                .pixels_fit(&pixels, SurfaceFit::Fit)
                .opacity(if detail { 0.24 } else { 0.34 }),
        ];
    }
    Vec::new()
}

/// 顶部 Hero 的水印文字（只在没有真实图标/官方宽图时作为兜底装饰）。

pub fn hero_watermark(app: &AppItem, height: f32) -> El {
    let s = height / 140.0;
    el().pin(None, Some(34.0), Some(44.0), None).child(
        text(app.watermark.clone())
            .font(TextStyle::new(30.0 * s, 800.0).tracking(2.0))
            .color(a(app.art.line, 0.15)),
    )
}

/// 应用图标方块：从应用图标渐变色到前景色 glyph。
pub fn app_icon_tile(s: &crate::AppState, app: &AppItem, size: f32, radius: f32, glyph: f32) -> El {
    if let Some(pixels) = s.icon_pixels(app) {
        return el()
            .size(size, size)
            .radius(radius)
            .clip_rounded(radius)
            .shadow(size * 0.14, size * 0.32, theme::black(0.32))
            .pixels(&pixels);
    }
    let c1 = hex(app.icon[0]);
    let c2 = hex(app.icon[1]);
    el().size(size, size)
        .radius(radius)
        .fill(c1)
        .linear_gradient(0.75, [(0.0, c1), (1.0, c2)])
        .clip_rounded(radius)
        .border(1.0, white(0.2))
        .shadow(size * 0.16, size * 0.36, theme::black(0.35))
        .center()
        .child(icon(icons::app_icon(&app.id), glyph).color(hex(app.icon_fg)))
}
