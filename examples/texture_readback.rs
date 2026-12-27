//! Example to demonstrate reading texture data back to CPU from a compute shader.
//! Press Space to cycle through different inputs to the shader to demonstrate reactivity.
//! `cargo run --example texture_readback`
use bevy::{
    asset::RenderAssetUsages,
    prelude::*,
    render::{
        RenderApp,
        extract_component::ExtractComponent,
        gpu_readback::{Readback, ReadbackComplete},
        render_resource::{AsBindGroup, Extent3d, TextureDimension, TextureFormat, TextureUsages},
    },
    shader::ShaderRef,
};
use bevy_compute_shader_trait::{
    ComputeComplete, ComputeNode, ComputeReady, ComputeShader, ComputeShaderPlugin,
};
use image::DynamicImage;

fn main() {
    App::new()
        .add_plugins((
            DefaultPlugins,
            ComputeShaderPlugin::<ShaderTextureGenerator>::default(),
        ))
        .insert_resource(ClearColor(Color::BLACK))
        .add_systems(Startup, setup)
        .add_systems(Update, reload_on_space)
        .run();
}

/// Visualize the compute shader output as a sprite.
fn setup(world: &mut World) {
    world.commands().spawn(Camera2d);
    let shader = ShaderTextureGenerator::from_world(world);
    world
        .commands()
        .spawn((
            Transform {
                scale: Vec3::splat(5.0),
                ..default()
            },
            Sprite::from_image(shader.texture.clone()),
            ComputeNode::<ShaderTextureGenerator> {
                limit: 1,
                ..default()
            },
            shader,
        ))
        .observe(ShaderTextureGenerator::on_compute_ready)
        .observe(ShaderTextureGenerator::on_compute_complete)
        .observe(ShaderTextureGenerator::on_readback);
}

/// Update the inputs to the shader on Space.
fn reload_on_space(
    inputs: Res<ButtonInput<KeyCode>>,
    mut shaders: Query<&mut ShaderTextureGenerator>,
    mut count: Local<usize>,
) {
    if inputs.just_pressed(KeyCode::Space) {
        for mut shader in shaders.iter_mut() {
            *count = (*count + 1) % 4;
            shader.color = match *count {
                0 => LinearRgba::new(1.0, 1.0, 1.0, 1.0),
                1 => LinearRgba::new(0.2, 1.0, 1.0, 1.0),
                2 => LinearRgba::new(1.0, 0.2, 1.0, 1.0),
                3 => LinearRgba::new(1.0, 1.0, 0.2, 1.0),
                _ => unreachable!(),
            };
        }
    }
}

// Custom compute shader input.
#[derive(AsBindGroup, Component, ExtractComponent, Clone, Debug)]
#[extract_app(RenderApp)]
#[extract_component_filter(Changed<Self>)]
pub struct ShaderTextureGenerator {
    // Texture for the GPU to write to.
    #[storage_texture(0, image_format=Rgba32Float, access=WriteOnly)]
    texture: Handle<Image>,

    // Input color
    #[uniform(1)]
    pub color: LinearRgba,
}
impl ShaderTextureGenerator {
    /// Defines the generated image size.
    fn image_size() -> Extent3d {
        Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        }
    }
    /// Insert readback when shader is loaded.
    fn on_compute_ready(
        trigger: On<ComputeReady<Self>>,
        shaders: Query<&Self>,
        mut commands: Commands,
    ) {
        info!("on_compute_ready");
        let shader = shaders.get(trigger.entity).unwrap();
        commands
            .entity(trigger.entity)
            .insert(Readback::texture(shader.texture.clone()));
    }
    /// Insert readback when shader is loaded.
    fn on_compute_complete(trigger: On<ComputeComplete<Self>>, mut commands: Commands) {
        info!("on_compute_complete");
        commands.entity(trigger.entity).remove::<Readback>();
    }
    /// Handle readback events.
    fn on_readback(trigger: On<ReadbackComplete>) {
        info!("on_readback");
        let pixels = trigger
            .data
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
            .collect();
        let size = Self::image_size();
        let Some(image) = image::Rgba32FImage::from_raw(size.width, size.height, pixels) else {
            return;
        };
        if let Err(e) = DynamicImage::from(image)
            .to_rgba8()
            .save("output/readback_output.png")
        {
            warn!("Failed to save PNG: {e}");
        }
    }
}
impl ComputeShader for ShaderTextureGenerator {
    fn compute_shader() -> ShaderRef {
        "shaders/texture_readback.wesl".into()
    }
    fn workgroup_size() -> UVec3 {
        UVec3::new(1, 1, 1)
    }
    fn workgroup_count(&self) -> UVec3 {
        let image_size = Self::image_size();
        UVec3::new(image_size.width, image_size.height, 1)
    }
}
impl FromWorld for ShaderTextureGenerator {
    /// Initialize the shader with empty textures.
    fn from_world(world: &mut World) -> Self {
        let size = Self::image_size();
        let pixel = 0f32.to_le_bytes().repeat(4);
        let mut image = Image::new_fill(
            size,
            TextureDimension::D2,
            &pixel,
            TextureFormat::Rgba32Float,
            RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD,
        );
        image.texture_descriptor.usage |= TextureUsages::COPY_SRC | TextureUsages::STORAGE_BINDING;
        Self {
            texture: world.add_asset(image.clone()),
            color: LinearRgba::new(1.0, 1.0, 1.0, 1.0),
        }
    }
}
