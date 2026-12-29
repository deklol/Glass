//! Only the exiting launcher's existing texture is masked. All outlines have
//! eight cubic segments so Composition can interpolate their control points.
use super::*;

pub(super) const DURATION: f32 = 416.;
pub(super) const REFLOW: f32 = 190.;
type Half = [(i16, i16); 13];

// Right half from crown to outlet, in hundredths of the icon size. The
// opening frame clears a magnified face. At 40% the outlet locks in place.
#[rustfmt::skip]
const SHAPES: &[(f32, Half);10] = &[
    (0.00, [(0,-60), (80,-60), (100,-60), (100,45), (100,80), (100,100), (100,120), (100,130), (100,137), (100,140), (100,150), (80,150), (0,150)]),
    (0.15, [(0,1), (36,1), (49,12), (49,47), (49,66), (47,78), (38,87), (32,93), (24,97), (18,99), (13,101), (7,102), (0,102)]),
    (0.28, [(0,4), (25,4), (43,20), (43,46), (43,63), (34,77), (22,85), (12,92), (10,97), (8,104), (7,108), (4,110), (0,110)]),
    (0.40, [(0,8), (21,8), (38,25), (38,46), (38,62), (30,73), (18,80), (7,86), (4,97), (4,112), (4,117), (2,120), (0,120)]),
    (0.52, [(0,15), (18,15), (33,30), (33,49), (33,62), (25,72), (15,78), (6,84), (3,94), (3,115), (3,119), (2,120), (0,120)]),
    (0.64, [(0,30), (15,30), (26,42), (26,57), (26,68), (20,76), (12,81), (5,86), (3,98), (3,115), (3,119), (2,120), (0,120)]),
    (0.74, [(0,51), (11,51), (19,60), (19,72), (19,80), (15,86), (9,91), (4,95), (3,105), (3,116), (3,119), (2,120), (0,120)]),
    (0.84, [(0,79), (7,79), (12,85), (12,92), (12,98), (9,102), (6,106), (3,110), (2,113), (2,117), (2,119), (1,120), (0,120)]),
    (0.93, [(0,104), (3,104), (5,107), (5,110), (5,113), (4,115), (3,116), (2,117), (2,118), (2,119), (2,120), (1,120), (0,120)]),
    (1.00, [(0,118), (1,118), (1,118), (1,119), (1,119), (1,119), (1,119), (1,119), (1,120), (1,120), (1,120), (1,120), (0,120)]),
];

#[rustfmt::skip]
const FLOW:&[(f32,[f32;5])]=&[
    (0.00,[1.000,1.000,0.000,0.000,1.000]),
    (0.12,[1.055,0.935,-0.022,0.030,1.000]),
    (0.25,[1.000,1.130,0.025,0.540,1.000]),
    (0.40,[0.950,1.380,0.120,0.880,1.000]),
    (0.58,[0.830,1.350,0.220,1.000,1.000]),
    (0.74,[0.610,1.060,0.370,1.000,1.000]),
    (0.84,[0.430,0.710,0.510,1.000,0.920]),
    (0.93,[0.220,0.400,0.630,0.820,0.540]),
    (1.00,[0.060,0.120,0.690,0.000,0.000]),
];

// Hermite tangents vanish at reversals and flat sections. In particular the
// stream cannot overshoot the outlet once it reaches the taskbar edge.
fn sample<const N: usize>(keys: &[(f32, [f32; N])], time: f32) -> [f32; N] {
    let i = keys
        .partition_point(|(t, _)| *t < time)
        .saturating_sub(1)
        .min(keys.len() - 2);
    let span = keys[i + 1].0 - keys[i].0;
    let u = (time - keys[i].0) / span;
    std::array::from_fn(|axis| {
        let value = |n: usize| keys[n].1[axis];
        let slope = |n: usize| (value(n + 1) - value(n)) / (keys[n + 1].0 - keys[n].0);
        let tangent = |n: usize| {
            if n == 0 || n == keys.len() - 1 {
                return 0.;
            }
            let (a, b) = (slope(n - 1), slope(n));
            if a * b <= 0. {
                0.
            } else {
                2. * a * b / (a + b)
            }
        };
        let mix = u * u * (3. - 2. * u);
        value(i) * (1. - mix)
            + value(i + 1) * mix
            + span * u * (1. - u) * ((1. - u) * tangent(i) - u * tangent(i + 1))
    })
}

fn coordinates(half: Half) -> [f32; 26] {
    half.map(|(x, y)| [f32::from(x), f32::from(y)])
        .as_flattened()
        .try_into()
        .expect("13 coordinate pairs")
}

struct Outline {
    half: [f32; 26],
    size: Vector2,
    edge: BarEdge,
}
impl Outline {
    fn point(&self, index: usize) -> Vector2 {
        let point = 2 * index.min(24 - index);
        let (x, y) = (self.half[point], self.half[point + 1]);
        let x = if index <= 12 { x } else { -x };
        let (dx, dy) = self.edge.offset(x * 0.01, y * 0.01 - 0.5);
        Vector2::new(self.size.X * (0.5 + dx), self.size.Y * (0.5 + dy))
    }
}

pub(super) fn drain(c: &Compositor, layer: &Layer, edge: BarEdge, speed: f32) -> Result<Duration> {
    let size = layer.visual.Size()?;
    let duration = transitions::span(DURATION, speed);
    let linear = c.CreateLinearEasingFunction()?;
    let outline = c.CreatePathGeometry()?;
    let path = c.CreatePathKeyFrameAnimation()?;
    let centre = c.CreateVector2KeyFrameAnimation()?;
    let radius = c.CreateVector2KeyFrameAnimation()?;
    let sheen = c.CreateScalarKeyFrameAnimation()?;
    let fade = c.CreateScalarKeyFrameAnimation()?;
    let stretch = c.CreateVector3KeyFrameAnimation()?;
    let pull = c.CreateVector3KeyFrameAnimation()?;
    path.SetDuration(duration)?;
    centre.SetDuration(duration)?;
    radius.SetDuration(duration)?;
    sheen.SetDuration(duration)?;
    fade.SetDuration(duration)?;
    stretch.SetDuration(duration)?;
    pull.SetDuration(duration)?;

    let knots = SHAPES.map(|(t, half)| (t, coordinates(half)));
    for frame in 0..=40 {
        let t = frame as f32 / 40.;
        let half = sample(&knots, t);
        let profile = Outline { half, size, edge };
        let shape = curves::path(std::array::from_fn::<_, 25, _>(|i| profile.point(i)))?;
        if t == 0. {
            outline.SetPath(&shape)?;
        }
        path.InsertKeyFrameWithEasingFunction(t, &shape, &linear)?;
        let r = half[6] * 0.01;
        let cy = half[7] * 0.01;
        let (dx, dy) = edge.offset(0., (cy - 0.5) / 1.4);
        centre.InsertKeyFrameWithEasingFunction(t, Vector2::new(0.5 + dx, 0.5 + dy), &linear)?;
        let (rx, ry) = edge.axes(r, r / 1.4);
        radius.InsertKeyFrameWithEasingFunction(t, Vector2::new(rx, ry), &linear)?;
        let [x, y, dy, light, alpha] = sample(FLOW, t);
        let (x, y) = edge.axes(x, y);
        stretch.InsertKeyFrameWithEasingFunction(t, Vector3::new(x, y, 1.), &linear)?;
        let (dx, dy) = edge.offset(0., dy);
        pull.InsertKeyFrameWithEasingFunction(
            t,
            Vector3::new(dx * size.X, dy * size.Y, 0.),
            &linear,
        )?;
        sheen.InsertKeyFrameWithEasingFunction(t, light, &linear)?;
        fade.InsertKeyFrameWithEasingFunction(t, alpha, &linear)?;
    }
    let brush = c.CreateRadialGradientBrush()?;
    let stops = brush.ColorStops()?;
    for (at, rgb, alpha) in [
        (0., 0xffffff, 0.95),
        (0.14, 0xffffff, 0.70),
        (0.32, 0xffffff, 0.12),
        (0.66, 0xcfeeff, 0.05),
        (0.88, 0x263951, 0.17),
        (1., 0xe5f6ff, 0.53),
    ] {
        stops
            .Append(&c.CreateColorGradientStopWithOffsetAndColor(at, frame::color(rgb, alpha))?)?;
    }
    brush.SetGradientOriginOffset(Vector2::new(-0.36, -0.42))?;
    let shine = c.CreateSpriteVisual()?;
    let (x, y) = edge.axes(0., 0.2);
    shine.SetSize(Vector2::new((1. + 2. * x) * size.X, (1. + 2. * y) * size.Y))?;
    shine.SetOffset(Vector3::new(-x * size.X, -y * size.Y, 0.))?;
    shine.SetBrush(&brush)?;
    shine.SetOpacity(0.)?;
    let clip = c.CreateGeometricClipWithGeometry(&outline)?;
    let settle = c.CreateVector3KeyFrameAnimation()?;
    settle.SetDuration(transitions::span(54., speed))?;
    settle.InsertKeyFrameWithEasingFunction(1., zoom(1.), &linear)?;
    layer.face.StartAnimation(h!("Scale"), &settle)?;
    layer.visual.SetClip(&clip)?;
    layer.visual.Children()?.InsertAtTop(&shine)?;
    outline.StartAnimation(h!("Path"), &path)?;
    brush.StartAnimation(h!("EllipseCenter"), &centre)?;
    brush.StartAnimation(h!("EllipseRadius"), &radius)?;
    shine.StartAnimation(h!("Opacity"), &sheen)?;
    layer.content.StartAnimation(h!("Scale"), &stretch)?;
    layer.content.StartAnimation(h!("Offset"), &pull)?;
    layer.visual.StartAnimation(h!("Opacity"), &fade)?;
    Ok(transitions::elapsed(duration))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bulb_drains_into_one_fixed_tip_and_mirrors_for_the_top_bar() {
        let mut previous = 101;
        for &(t, half) in SHAPES {
            let bottom = Outline {
                half: coordinates(half),
                size: Vector2::new(100., 100.),
                edge: BarEdge::Bottom,
            };
            let top = Outline {
                edge: BarEdge::Top,
                ..bottom
            };
            let left = Outline {
                edge: BarEdge::Left,
                ..bottom
            };
            let right = Outline {
                edge: BarEdge::Right,
                ..bottom
            };
            assert!(half[3].0 < previous);
            previous = half[3].0;
            assert!(half.windows(2).all(|p| p[0].1 <= p[1].1));
            for i in 0..=24 {
                assert!((bottom.point(i).Y + top.point(i).Y - 100.).abs() < 0.001);
                assert_eq!(right.point(i).X, bottom.point(i).Y);
                assert_eq!(left.point(i).X, top.point(i).Y);
                assert_eq!(left.point(i).Y, bottom.point(i).X);
                assert!((bottom.point(i).X + bottom.point(24 - i).X - 100.).abs() < 0.001);
            }
            if t >= 0.4 {
                assert_eq!(half[12], (0, 120));
            }
            if (0.4..=0.64).contains(&t) {
                assert!(half[3].0 > 6 * half[9].0);
            }
        }
    }
}
