//! Feed closed contours to Composition clips, strokes and edge films.
use super::*;
use windows::{
    Graphics::{IGeometrySource2D, IGeometrySource2D_Impl},
    Win32::{
        Graphics::Direct2D::{Common::*, *},
        System::WinRT::Graphics::Direct2D::{
            IGeometrySource2DInterop, IGeometrySource2DInterop_Impl,
        },
    },
    core::{Ref, implement},
};

pub(super) fn path<const N: usize>(points: [Vector2; N]) -> Result<CompositionPath> {
    const {
        assert!(N >= 4 && (N - 1).is_multiple_of(3));
    }
    Contours::Cubics(Box::new(points)).compose()
}

pub(super) fn film<const N: usize>(rings: Vec<[Vector2; N]>) -> Result<CompositionPath> {
    Contours::Edges(rings.into_flattened(), N).compose()
}

enum Contours {
    Cubics(Box<[Vector2]>),
    Edges(Vec<Vector2>, usize),
}

impl Contours {
    fn compose(self) -> Result<CompositionPath> {
        let source: IGeometrySource2D = Curves(self).into();
        CompositionPath::Create(&source)
    }
}

#[implement(IGeometrySource2D, IGeometrySource2DInterop)]
struct Curves(Contours);
impl IGeometrySource2D_Impl for Curves_Impl {}

#[allow(non_snake_case)]
impl IGeometrySource2DInterop_Impl for Curves_Impl {
    fn GetGeometry(&self) -> Result<ID2D1Geometry> {
        // SAFETY: The geometry keeps its factory alive. No device context is shared.
        unsafe {
            self.build(&D2D1CreateFactory::<ID2D1Factory>(
                D2D1_FACTORY_TYPE_MULTI_THREADED,
                None,
            )?)
        }
    }
    fn TryGetGeometryUsingFactory(&self, factory: Ref<'_, ID2D1Factory>) -> Result<ID2D1Geometry> {
        self.build(factory.ok()?)
    }
}

impl Curves {
    fn build(&self, factory: &ID2D1Factory) -> Result<ID2D1Geometry> {
        // SAFETY: The sink is local. Every figure is closed before publishing the path.
        unsafe {
            let path = factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            match &self.0 {
                Contours::Cubics(points) => {
                    sink.BeginFigure(points[0], D2D1_FIGURE_BEGIN_FILLED);
                    for points in points[1..].chunks_exact(3) {
                        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                            point1: points[0],
                            point2: points[1],
                            point3: points[2],
                        });
                    }
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                }
                Contours::Edges(vertices, n) => {
                    // Outer and inner edges wind in opposite directions. Adjacent wet
                    // edges can overlap without cutting a hole through the join.
                    sink.SetFillMode(D2D1_FILL_MODE_WINDING);
                    for points in vertices.chunks_exact(*n) {
                        sink.BeginFigure(
                            (points[n - 1] + points[0]) * 0.5,
                            D2D1_FIGURE_BEGIN_FILLED,
                        );
                        // Batch the entire rim to avoid a COM call for every control point.
                        let mut batch = [D2D1_QUADRATIC_BEZIER_SEGMENT::default(); 128];
                        for (chunk, controls) in points.chunks(batch.len()).enumerate() {
                            let start = chunk * batch.len();
                            for (i, &control) in controls.iter().enumerate() {
                                batch[i] = D2D1_QUADRATIC_BEZIER_SEGMENT {
                                    point1: control,
                                    point2: (control + points[(start + i + 1) % n]) * 0.5,
                                };
                            }
                            sink.AddQuadraticBeziers(&batch[..controls.len()]);
                        }
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    }
                }
            }
            sink.Close()?;
            path.cast()
        }
    }
}
#[cfg(test)]
pub(super) fn sample_film<const N: usize>(
    rings: Vec<[Vector2; N]>,
    origin: Vector2,
    width: usize,
    height: usize,
    samples: f32,
) -> Result<Vec<u8>> {
    assert!(samples.is_finite() && samples > 0.);
    let mut mask = Vec::with_capacity(width * height);
    // SAFETY: The test owns both factory and geometry. Sample the same winding
    // fill and quadratic curves as the compositor, in unscaled layer coordinates.
    unsafe {
        let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_MULTI_THREADED, None)?;
        let film = Curves(Contours::Edges(rings.into_flattened(), N)).build(&factory)?;
        for y in 0..height {
            let dy = (y as f32 + 0.5) / samples;
            for x in 0..width {
                let point = origin + Vector2::new((x as f32 + 0.5) / samples, dy);
                let inside = film.FillContainsPoint(point, None, 0.05)?.as_bool();
                mask.push(if inside { 255 } else { 0 });
            }
        }
    }
    Ok(mask)
}

#[cfg(test)]
pub(super) fn check_clear<const N: usize>(
    rings: Vec<[Vector2; N]>,
    content: &[Rect],
) -> Result<()> {
    // SAFETY: Tests own the D2D factory and both geometries, with no window or screen capture.
    unsafe {
        let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_MULTI_THREADED, None)?;
        let edge = Curves(Contours::Edges(rings.into_flattened(), N)).build(&factory)?;
        assert!(edge.ComputeArea(None, 0.1)? > 0.);
        for r in content {
            let interior = factory.CreateRectangleGeometry(&D2D_RECT_F {
                left: r.x,
                top: r.y,
                right: r.x + r.width,
                bottom: r.y + r.height,
            })?;
            assert_eq!(
                edge.CompareWithGeometry(&interior, None, 0.1)?,
                D2D1_GEOMETRY_RELATION_DISJOINT
            );
        }
    }
    Ok(())
}
