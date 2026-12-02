//! Renders small scenes off screen and checks pixels. Needs a GPU adapter.

use render::{Border, Color, Gpu, OffscreenTarget, Quad, Rect, Renderer, Scene, Shadow, TextStyle, TextSystem};

const W: u32 = 200;
const H: u32 = 100;
const RED: Color = Color::rgb8(255, 0, 0);
const BLUE: Color = Color::rgb8(0, 0, 255);

struct Fixture {
    gpu: Gpu,
    renderer: Renderer,
    text: TextSystem,
    target: OffscreenTarget,
}

impl Fixture {
    fn new() -> Fixture {
        let gpu = Gpu::headless();
        Fixture {
            renderer: Renderer::new(&gpu, render::FORMAT),
            text: TextSystem::new(),
            target: OffscreenTarget::new(&gpu, W, H),
            gpu,
        }
    }

    fn draw(&mut self, scene: &Scene) -> Vec<u8> {
        let done = self
            .renderer
            .render(&self.gpu, &mut self.text, &self.target.view, Color::WHITE, scene);
        self.gpu.wait(done);
        self.target.read_pixels(&self.gpu)
    }
}

fn pixel(pixels: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * W + x) * 4) as usize;
    pixels[i..i + 4].try_into().unwrap()
}

const WHITE_PX: [u8; 4] = [255, 255, 255, 255];
const RED_PX: [u8; 4] = [255, 0, 0, 255];
const BLUE_PX: [u8; 4] = [0, 0, 255, 255];

#[test]
fn an_empty_scene_is_the_clear_colour() {
    let mut f = Fixture::new();
    let pixels = f.draw(&Scene::new(W as f32, H as f32));
    assert_eq!(pixels.len(), (W * H * 4) as usize);
    assert!(pixels.chunks(4).all(|p| p == WHITE_PX));
}

#[test]
fn a_quad_fills_exactly_its_rectangle() {
    let mut f = Fixture::new();
    let mut scene = Scene::new(W as f32, H as f32);
    scene.quad(Rect::new(20.0, 10.0, 50.0, 30.0), RED, None, 0.0);
    let pixels = f.draw(&scene);
    assert_eq!(pixel(&pixels, 20, 10), RED_PX);
    assert_eq!(pixel(&pixels, 69, 39), RED_PX);
    assert_eq!(pixel(&pixels, 19, 10), WHITE_PX);
    assert_eq!(pixel(&pixels, 70, 39), WHITE_PX);
    assert_eq!(pixel(&pixels, 69, 40), WHITE_PX);
}

#[test]
fn a_border_is_drawn_inside_the_rectangle() {
    let mut f = Fixture::new();
    let mut scene = Scene::new(W as f32, H as f32);
    scene.quad(
        Rect::new(20.0, 10.0, 50.0, 30.0),
        RED,
        Some(Border {
            width: 2.0,
            color: BLUE,
        }),
        0.0,
    );
    let pixels = f.draw(&scene);
    assert_eq!(pixel(&pixels, 20, 25), BLUE_PX);
    assert_eq!(pixel(&pixels, 21, 25), BLUE_PX);
    assert_eq!(pixel(&pixels, 22, 25), RED_PX);
    assert_eq!(pixel(&pixels, 45, 39), BLUE_PX);
    assert_eq!(pixel(&pixels, 45, 37), RED_PX);
    assert_eq!(pixel(&pixels, 19, 25), WHITE_PX);
}

#[test]
fn rounded_corners_leave_the_corner_pixel_clear() {
    let mut f = Fixture::new();
    let mut scene = Scene::new(W as f32, H as f32);
    scene.quad(Rect::new(20.0, 10.0, 60.0, 60.0), RED, None, 12.0);
    let pixels = f.draw(&scene);
    assert_eq!(pixel(&pixels, 20, 10), WHITE_PX);
    assert_eq!(pixel(&pixels, 50, 40), RED_PX);
    assert_eq!(pixel(&pixels, 20, 40), RED_PX);
}

#[test]
fn later_commands_draw_over_earlier_ones_and_clips_limit_drawing() {
    let mut f = Fixture::new();
    let mut scene = Scene::new(W as f32, H as f32);
    scene.quad(Rect::new(0.0, 0.0, 100.0, 100.0), RED, None, 0.0);
    scene.push_clip(Rect::new(50.0, 0.0, 100.0, 50.0));
    scene.quad(Rect::new(0.0, 0.0, 200.0, 100.0), BLUE, None, 0.0);
    scene.pop_clip();
    let pixels = f.draw(&scene);
    assert_eq!(pixel(&pixels, 49, 25), RED_PX);
    assert_eq!(pixel(&pixels, 50, 25), BLUE_PX);
    assert_eq!(pixel(&pixels, 149, 49), BLUE_PX);
    assert_eq!(pixel(&pixels, 150, 25), WHITE_PX);
    assert_eq!(pixel(&pixels, 75, 50), RED_PX);
    assert!(scene.is_visible(&Rect::new(10.0, 10.0, 5.0, 5.0)));
    scene.push_clip(Rect::new(50.0, 0.0, 100.0, 50.0));
    assert!(!scene.is_visible(&Rect::new(10.0, 10.0, 5.0, 5.0)));
}

#[test]
fn text_draws_dark_pixels_inside_its_measured_box_only() {
    let mut f = Fixture::new();
    let layout = f.text.layout("1234", 12.0);
    assert!(layout.width > 10.0 && layout.width < 60.0, "width {}", layout.width);
    assert!((layout.height - 12.0 * render::LINE_HEIGHT).abs() < 0.01);
    assert!(f.text.layout("12345678", 12.0).width > layout.width * 1.5);

    let mut scene = Scene::new(W as f32, H as f32);
    scene.text(&layout, 40.0, 30.0, Color::BLACK);
    let pixels = f.draw(&scene);
    let dark = |x: u32, y: u32| pixel(&pixels, x, y)[0] < 128;
    let inside = Rect::new(39.0, 29.0, layout.width + 2.0, layout.height + 2.0);
    let mut count = 0;
    for y in 0..H {
        for x in 0..W {
            if dark(x, y) {
                count += 1;
                assert!(
                    inside.contains(x as f32, y as f32),
                    "ink at ({x}, {y}) outside the text box"
                );
            }
        }
    }
    assert!(count > 20, "only {count} dark pixels");

    // The same scene renders the same pixels again, now from the warm atlas.
    assert!(f.draw(&scene) == pixels);

    // A clip removes the text.
    let mut clipped = Scene::new(W as f32, H as f32);
    clipped.push_clip(Rect::new(0.0, 0.0, 30.0, 100.0));
    clipped.text(&layout, 40.0, 30.0, Color::BLACK);
    assert!(f.draw(&clipped).chunks(4).all(|p| p == WHITE_PX));
}

#[test]
fn layouts_are_cached_until_a_frame_passes_without_them() {
    let mut text = TextSystem::new();
    let a = text.layout("7", 12.0);
    assert!(std::rc::Rc::ptr_eq(&a, &text.layout("7", 12.0)));
    text.layout("8", 12.0);
    assert_eq!(text.cached(), 2);
    text.end_frame();
    text.layout("8", 12.0);
    text.end_frame();
    assert_eq!(text.cached(), 1);
}

#[test]
fn text_wraps_to_a_width_and_bold_is_wider_than_regular() {
    let mut text = TextSystem::new();
    let style = TextStyle {
        size: 14.0,
        weight: 400,
        line_height: 20.0,
    };
    let sentence = "The export for last quarter is ready and I attached the summary to the ticket.";
    let one_line = text.layout_styled(sentence, style, None);
    assert_eq!(one_line.height, 20.0);
    let wrapped = text.layout_styled(sentence, style, Some(200.0));
    assert!(wrapped.width <= 200.0, "width {}", wrapped.width);
    assert!(
        wrapped.height >= 60.0 && wrapped.height % 20.0 == 0.0,
        "height {}",
        wrapped.height
    );
    // Wide enough for the whole sentence: one line again.
    assert_eq!(
        text.layout_styled(sentence, style, Some(one_line.width + 1.0)).height,
        20.0
    );

    let regular = text.layout_styled("Total revenue", TextStyle::new(24.0), None);
    let bold = text.layout_styled(
        "Total revenue",
        TextStyle {
            weight: 700,
            ..TextStyle::new(24.0)
        },
        None,
    );
    assert!(
        bold.width > regular.width,
        "bold {} regular {}",
        bold.width,
        regular.width
    );
    assert_eq!(
        text.layout_styled("", style, None).height,
        20.0,
        "empty text still has a line"
    );
}

#[test]
fn each_corner_has_its_own_radius() {
    let mut f = Fixture::new();
    let mut scene = Scene::new(W as f32, H as f32);
    // Rounded at the top only, like a table header inside a card.
    scene.draw(Quad {
        rect: Rect::new(20.0, 10.0, 80.0, 60.0),
        fill: RED,
        border: None,
        radii: [16.0, 16.0, 0.0, 0.0],
        rotation: 0.0,
    });
    let pixels = f.draw(&scene);
    assert_eq!(pixel(&pixels, 20, 10), WHITE_PX);
    assert_eq!(pixel(&pixels, 99, 10), WHITE_PX);
    assert_eq!(pixel(&pixels, 20, 69), RED_PX);
    assert_eq!(pixel(&pixels, 99, 69), RED_PX);
    assert_eq!(pixel(&pixels, 60, 10), RED_PX);
}

#[test]
fn a_radius_of_half_the_size_draws_a_circle() {
    let mut f = Fixture::new();
    let mut scene = Scene::new(W as f32, H as f32);
    scene.quad(Rect::new(20.0, 20.0, 40.0, 40.0), BLUE, None, 20.0);
    let pixels = f.draw(&scene);
    assert_eq!(pixel(&pixels, 40, 40), BLUE_PX);
    assert_eq!(pixel(&pixels, 21, 40), BLUE_PX);
    assert_eq!(pixel(&pixels, 40, 58), BLUE_PX);
    // 26 px from the centre along the diagonal is outside the circle.
    assert_eq!(pixel(&pixels, 22, 22), WHITE_PX);
    assert_eq!(pixel(&pixels, 58, 58), WHITE_PX);
}

#[test]
fn a_shadow_fades_out_beyond_its_rectangle() {
    let mut f = Fixture::new();
    let mut scene = Scene::new(W as f32, H as f32);
    let rect = Rect::new(60.0, 20.0, 80.0, 40.0);
    scene.shadow(
        rect,
        [8.0; 4],
        Shadow {
            x: 0.0,
            y: 4.0,
            blur: 12.0,
            color: Color { a: 0.5, ..Color::BLACK },
        },
    );
    scene.quad(rect, Color::WHITE, None, 8.0);
    let pixels = f.draw(&scene);
    let grey = |x: u32, y: u32| pixel(&pixels, x, y)[0];
    assert_eq!(grey(100, 40), 255, "the card covers the shadow");
    // Below the card the shadow shows, darker near the card than further out.
    assert!(grey(100, 62) < grey(100, 70), "{} {}", grey(100, 62), grey(100, 70));
    assert!(grey(100, 62) < 250 && grey(100, 62) > 120, "{}", grey(100, 62));
    assert_eq!(grey(100, 80), 255, "gone a blur beyond the shifted edge");
    assert_eq!(grey(30, 40), 255);
}

#[test]
fn a_turned_square_covers_its_diamond() {
    let mut f = Fixture::new();
    let quad = |rotation| Quad {
        rect: Rect::new(80.0, 30.0, 40.0, 40.0),
        fill: RED,
        border: None,
        radii: [0.0; 4],
        rotation,
    };
    let mut upright = Scene::new(W as f32, H as f32);
    upright.draw(quad(0.0));
    let pixels = f.draw(&upright);
    assert_eq!(pixel(&pixels, 82, 32), RED_PX);
    assert_eq!(pixel(&pixels, 100, 26), WHITE_PX);

    // An eighth of a turn: the corners point up, down, left and right.
    let mut turned = Scene::new(W as f32, H as f32);
    turned.draw(quad(0.125));
    let pixels = f.draw(&turned);
    assert_eq!(pixel(&pixels, 100, 50), RED_PX);
    assert_eq!(
        pixel(&pixels, 82, 32),
        WHITE_PX,
        "the upright corner is outside the diamond"
    );
    assert_eq!(
        pixel(&pixels, 100, 26),
        RED_PX,
        "the diamond's top point is above the upright square"
    );
    assert_eq!(pixel(&pixels, 124, 50), RED_PX);

    // A whole turn is no turn.
    let mut full = Scene::new(W as f32, H as f32);
    full.draw(quad(1.0));
    assert_eq!(pixel(&f.draw(&full), 82, 32), RED_PX);
}
