//! Xsource Vulkan compatibility for sp-fidelity-wgpu 0.3.8.
//!
//! The accumulator passes a pointer to a struct member into ten functions.
//! Naga 30.0.2 validates those calls but its SPIR-V writer panics while
//! looking up the access chain in its expression cache. Use an addressable
//! local with exactly the same lifetime as the accumulation loop. Keep the
//! original samples, weights and order, including variance estimation.
use sp_fidelity::error::{FFX_ERROR_BACKEND_API_ERROR, FfxErrorCode};

pub(super) fn lower_box(source: String) -> Result<String, FfxErrorCode> {
    const MEMBER: &str = "&((*data).clippingBox)";
    const START: &str = "fn ComputeUpsampledColorAndWeight(";
    const END: &str = "RectificationBoxComputeVarianceBoxData_RectificationBox(&localBox);";
    if !source.contains(MEMBER) {
        return Ok(source);
    }
    let Some((prefix, body)) = source.split_once(START) else {
        return Err(FFX_ERROR_BACKEND_API_ERROR);
    };
    let Some((signature, body)) = body.split_once('{') else {
        return Err(FFX_ERROR_BACKEND_API_ERROR);
    };
    let rewritten = body.replace(MEMBER, "&localBox");
    let Some((accumulate, rest)) = rewritten.split_once(END) else {
        return Err(FFX_ERROR_BACKEND_API_ERROR);
    };
    if rest.contains("&localBox") {
        return Err(FFX_ERROR_BACKEND_API_ERROR);
    }
    Ok(format!(
        "{prefix}{START}{signature}{{\n    var localBox = (*data).clippingBox;{accumulate}{END}\n    (*data).clippingBox = localBox;{rest}"
    ))
}
