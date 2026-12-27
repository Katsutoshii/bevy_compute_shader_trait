# `bevy_compute_shader_trait`

[![License](https://img.shields.io/badge/license-MIT%2FApache-blue.svg)](https://github.com/Katsutoshii/bevy_compute_shader_trait#license)
[![Crates.io](https://img.shields.io/crates/v/bevy_compute_shader_trait.svg)](https://crates.io/crates/bevy_compute_shader_trait)
[![Docs](https://docs.rs/bevy_compute_shader_trait/badge.svg)](https://docs.rs/bevy_compute_shader_trait/latest/bevy_compute_shader_trait/)

Crate to abstract away the boilerplate of creating compute shaders with readback in the Bevy game engine.

## Usage

```rs
use bevy_compute_shader_trait::{
    ComputeShader, ComputeShaderPlugin
};

/// Custom compute shader input.
#[derive(AsBindGroup, Resource, Clone, Debug, ExtractResource)]
pub struct CustomComputeShader {
    // Texture for the GPU to write to.
    #[storage_texture(0, image_format=Rgba32Float, access=WriteOnly)]
    texture: Handle<Image>,
}
impl ComputeShader for ShaderTextureGenerator {
    fn compute_shader() -> ShaderRef {
        "shaders/texture_readback.wesl".into()
    }
    fn workgroup_count(&self) -> UVec3 {
        UVec3::new(64, 64, 1)
    }
}

/// Spawn the shader component and a corresponding ComputeNode to track
/// its iterations.
fn setup(world: &mut World) {
    let shader = CustomComputeShader::from_world(world);
    commands.spawn(
        ComputeNode::<CustomComputeShader> {
            limit: 1,
            ..default()
        },
        shader
    );
}

fn main() {
    App::new()
        .add_plugins((
            ComputeShaderPlugin::<CustomComputeShader> {
                ..default()
            },
        ))
        .add_systems(Startup, setup)
        .run();
}
```

See `examples` for a working demo.

## Bevy support table

| bevy | bevy_compute_shader_trait |
| ---- | --------------------- |
| 0.20 | 0.20.0                |
| 0.19 | 0.19.0                |
| 0.18 | 0.18.0                |
| 0.17 | 0.2.0                 |
| 0.16 | 0.1.2                 |
