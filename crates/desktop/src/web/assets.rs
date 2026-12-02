pub const INDEX_HTML: &str = include_str!("../../web/index.html");
pub const STYLES_CSS: &str = include_str!("../../web/styles.css");
pub const APP_JS: &str = include_str!("../../web/app.js");

const GUIDE_STEP_1_ORDER: &[u8] = include_bytes!("../../web/guide/step-1-order.webp");
const GUIDE_STEP_2_DATACENTER: &[u8] = include_bytes!("../../web/guide/step-2-datacenter.webp");
const GUIDE_STEP_3_TARIFF: &[u8] = include_bytes!("../../web/guide/step-3-tariff.webp");
const GUIDE_STEP_4_OS_NETWORK: &[u8] = include_bytes!("../../web/guide/step-4-os-network.webp");
const GUIDE_STEP_5_EMAIL: &[u8] = include_bytes!("../../web/guide/step-5-email.webp");

pub fn guide_image(name: &str) -> Option<&'static [u8]> {
    match name {
        "step-1-order.webp" => Some(GUIDE_STEP_1_ORDER),
        "step-2-datacenter.webp" => Some(GUIDE_STEP_2_DATACENTER),
        "step-3-tariff.webp" => Some(GUIDE_STEP_3_TARIFF),
        "step-4-os-network.webp" => Some(GUIDE_STEP_4_OS_NETWORK),
        "step-5-email.webp" => Some(GUIDE_STEP_5_EMAIL),
        _ => None,
    }
}
