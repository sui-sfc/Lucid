//! WGSL シェーダーを GPU なしで検証する (実行時に初めて壊れていると分かるのを防ぐ)。

fn validate(name: &str, src: &str) {
    let module = naga::front::wgsl::parse_str(src).unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(src)));
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{name}: {e:?}"));
}

#[test]
fn background_shader_is_valid() {
    validate("background.wgsl", include_str!("../src/shaders/background.wgsl"));
}

#[test]
fn particle_shader_is_valid() {
    validate("particles.wgsl", include_str!("../src/shaders/particles.wgsl"));
}

#[test]
fn wire_shader_is_valid() {
    validate("wire.wgsl", include_str!("../src/shaders/wire.wgsl"));
}

#[test]
fn bloom_shader_is_valid() {
    validate("bloom.wgsl", include_str!("../src/shaders/bloom.wgsl"));
}

#[test]
fn post_shader_is_valid() {
    validate("post.wgsl", include_str!("../src/shaders/post.wgsl"));
}

#[test]
fn ui_shader_is_valid() {
    validate("ui.wgsl", include_str!("../src/shaders/ui.wgsl"));
}

#[test]
fn scene_shader_is_valid() {
    validate("scene.wgsl", include_str!("../src/shaders/scene.wgsl"));
}

#[test]
fn composite_shader_is_valid() {
    validate("composite.wgsl", include_str!("../src/shaders/composite.wgsl"));
}

#[test]
fn ring_shader_is_valid() {
    validate("ring.wgsl", include_str!("../src/shaders/ring.wgsl"));
}

#[test]
fn foreground_shader_is_valid() {
    validate("foreground.wgsl", include_str!("../src/shaders/foreground.wgsl"));
}

#[test]
fn city_shader_is_valid() {
    validate("city.wgsl", include_str!("../../lucid-city/src/shaders/city.wgsl"));
}

#[test]
fn nv12_shader_is_valid() {
    validate("nv12.wgsl", include_str!("../src/shaders/nv12.wgsl"));
}
