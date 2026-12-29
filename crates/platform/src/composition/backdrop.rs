//! Immutable, single-input effects. Composition supplies the sampled backdrop
//! through the brush parameter and reads the Direct2D properties by index.

use windows::{
    Foundation::{IPropertyValue, PropertyValue},
    Graphics::Effects::{
        IGraphicsEffect, IGraphicsEffect_Impl, IGraphicsEffectSource, IGraphicsEffectSource_Impl,
    },
    UI::Composition::{CompositionEffectFactory, CompositionEffectSourceParameter, Compositor},
    Win32::{
        Foundation::{E_BOUNDS, E_ILLEGAL_METHOD_CALL, E_INVALIDARG, E_NOTIMPL},
        Graphics::Direct2D::{
            CLSID_D2D1GaussianBlur, CLSID_D2D1Saturation, Common::D2D1_BORDER_MODE_HARD,
            D2D1_GAUSSIANBLUR_OPTIMIZATION_QUALITY,
        },
        System::WinRT::Graphics::Direct2D::{
            GRAPHICS_EFFECT_PROPERTY_MAPPING, IGraphicsEffectD2D1Interop,
            IGraphicsEffectD2D1Interop_Impl,
        },
    },
    core::{GUID, HSTRING, Interface, PCWSTR, Result, h, implement},
};

#[derive(Clone, Copy)]
enum Filter {
    Blur(f32),
    Saturation(f32),
}

#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct Node {
    filter: Filter,
    input: IGraphicsEffectSource,
}

impl IGraphicsEffectSource_Impl for Node_Impl {}

impl IGraphicsEffect_Impl for Node_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(match self.filter {
            Filter::Blur(_) => h!("Blur").clone(),
            Filter::Saturation(_) => h!("Saturation").clone(),
        })
    }

    fn SetName(&self, _: &HSTRING) -> Result<()> {
        Err(E_ILLEGAL_METHOD_CALL.into())
    }
}

impl IGraphicsEffectD2D1Interop_Impl for Node_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(match self.filter {
            Filter::Blur(_) => CLSID_D2D1GaussianBlur,
            Filter::Saturation(_) => CLSID_D2D1Saturation,
        })
    }

    fn GetNamedPropertyMapping(
        &self,
        _: &PCWSTR,
        _: *mut u32,
        _: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> Result<()> {
        // The factory exposes no animatable properties. Leave output pointers untouched.
        Err(E_NOTIMPL.into())
    }

    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(match self.filter {
            Filter::Blur(_) => 3,
            Filter::Saturation(_) => 1,
        })
    }

    fn GetProperty(&self, index: u32) -> Result<IPropertyValue> {
        // D2D Gaussian blur takes deviation, optimisation and border mode in order.
        // Hard borders prevent transparency bleeding in at the edge of a pill.
        let value = match (self.filter, index) {
            (Filter::Blur(n) | Filter::Saturation(n), 0) => PropertyValue::CreateSingle(n)?,
            (Filter::Blur(_), 1) => {
                PropertyValue::CreateUInt32(D2D1_GAUSSIANBLUR_OPTIMIZATION_QUALITY.0 as u32)?
            }
            (Filter::Blur(_), 2) => PropertyValue::CreateUInt32(D2D1_BORDER_MODE_HARD.0 as u32)?,
            _ => return Err(E_BOUNDS.into()),
        };
        value.cast()
    }

    fn GetSource(&self, index: u32) -> Result<IGraphicsEffectSource> {
        if index != 0 {
            return Err(E_BOUNDS.into());
        }
        Ok(self.input.clone())
    }

    fn GetSourceCount(&self) -> Result<u32> {
        Ok(1)
    }
}

pub(super) fn factory(
    c: &Compositor,
    deviation: f32,
    saturation: f32,
) -> Result<CompositionEffectFactory> {
    if !(0.0..=250.0).contains(&deviation) || !(0.0..=2.0).contains(&saturation) {
        return Err(E_INVALIDARG.into());
    }
    let source = CompositionEffectSourceParameter::Create(h!("Backdrop"))?;
    let blur = Node {
        filter: Filter::Blur(deviation),
        input: source.cast()?,
    };
    let root: IGraphicsEffect = Node {
        filter: Filter::Saturation(saturation),
        input: blur.into(),
    }
    .into();
    c.CreateEffectFactory(&root)
}
