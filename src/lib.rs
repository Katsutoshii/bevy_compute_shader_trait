use std::{fmt::Debug, hash::Hash, marker::PhantomData};

use bevy::{
    app::{App, Plugin},
    asset::AssetServer,
    ecs::{
        component::Component,
        entity::Entity,
        event::EntityEvent,
        lifecycle::RemovedComponents,
        query::{Changed, Without},
        resource::Resource,
        schedule::IntoScheduleConfigs,
        system::{Commands, Query, Res, ResMut, StaticSystemParam},
        world::Ref,
    },
    extract::MainEntity,
    material::AlphaMode,
    math::UVec3,
    render::{
        Extract, ExtractSchedule, MainWorld, Render, RenderApp, RenderStartup, RenderSystems,
        extract_component::ExtractComponent,
        material_bind_groups::FallbackBuffer,
        render_asset::RenderAssets,
        render_resource::{
            AsBindGroup, BindGroup, BindGroupLayoutDescriptor, CachedComputePipelineId,
            CachedPipelineState, ComputePassDescriptor, ComputePipelineDescriptor, PipelineCache,
        },
        renderer::{RenderContext, RenderDevice, RenderGraph, RenderGraphSystems},
        storage::GpuShaderBuffer,
        sync_world::{RenderEntity, SyncToRenderWorld},
    },
    shader::{ShaderDefVal, ShaderRef},
    utils::default,
};

/// Plugin to create all the required systems for using a custom compute shader.
pub struct ComputeShaderPlugin<S: ComputeShader> {
    pub _marker: PhantomData<S>,
}
impl<S: ComputeShader> Default for ComputeShaderPlugin<S> {
    fn default() -> Self {
        Self {
            _marker: PhantomData,
        }
    }
}
impl<S: ComputeShader> Plugin for ComputeShaderPlugin<S> {
    fn build(&self, app: &mut App) {
        app.register_required_components::<S, SyncToRenderWorld>();
        app.sub_app_mut(RenderApp)
            .add_systems(RenderStartup, ComputePipeline::<S>::init)
            .add_systems(
                Render,
                ComputeNodeBindGroup::<S>::prepare_bind_groups
                    .in_set(RenderSystems::PrepareBindGroups),
            )
            .add_systems(
                RenderGraph,
                ComputeNode::<S>::update.in_set(RenderGraphSystems::Begin),
            )
            .add_systems(
                ExtractSchedule,
                (ComputeNode::<S>::extract_nodes, ComputeNode::<S>::notify),
            );
    }
}

/// Trait to implement for a custom compute shader.
pub trait ComputeShader:
    AsBindGroup
    + Clone
    + Debug
    + Component
    + ExtractComponent<RenderApp, Out = Self, QueryFilter = Changed<Self>>
{
    /// Get a unique name for this class.
    fn unique_name() -> &'static str {
        std::any::type_name::<Self>()
    }
    /// Asset path or handle to the shader.
    fn compute_shader() -> ShaderRef;
    /// Workgroup size. Must be the same across all instances.
    fn workgroup_size() -> UVec3;
    /// Workgroup count.
    fn workgroup_count(&self) -> UVec3;
    /// Alpha mode.
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }
    /// Iteration limit for nodes of this compute shader.
    /// The default limit of zero means there is no limit.
    fn limit(&self) -> usize {
        0
    }
}

/// Defines the pipeline for the compute shader.
#[derive(Resource)]
pub struct ComputePipeline<S: ComputeShader> {
    pub layout: BindGroupLayoutDescriptor,
    pub pipeline: CachedComputePipelineId,
    _marker: PhantomData<S>,
}
impl<S: ComputeShader> ComputePipeline<S> {
    fn new(
        render_device: &RenderDevice,
        pipeline_cache: &PipelineCache,
        asset_server: &AssetServer,
    ) -> Self {
        let shader_ref = match S::compute_shader() {
            ShaderRef::Default => panic!("Must define compute_shader."),
            ShaderRef::Handle(handle) => handle,
            ShaderRef::Path(path) => asset_server.load(path),
        };
        let workgroup_size: UVec3 = S::workgroup_size();
        let layout = S::bind_group_layout_descriptor(&render_device);
        Self {
            layout: layout.clone(),
            pipeline: pipeline_cache.queue_compute_pipeline(ComputePipelineDescriptor {
                label: Some(S::unique_name().into()),
                layout: vec![layout],
                shader: shader_ref.clone(),
                shader_defs: vec![
                    ShaderDefVal::UInt("WORKGROUP_SIZE_X".into(), workgroup_size.x),
                    ShaderDefVal::UInt("WORKGROUP_SIZE_Y".into(), workgroup_size.y),
                    ShaderDefVal::UInt("WORKGROUP_SIZE_Z".into(), workgroup_size.z),
                ],
                entry_point: Some("main".into()),
                zero_initialize_workgroup_memory: true,
                ..default()
            }),
            _marker: PhantomData,
        }
    }
    fn init(
        render_device: Res<RenderDevice>,
        pipeline_cache: Res<PipelineCache>,
        asset_server: Res<AssetServer>,
        mut commands: Commands,
    ) {
        commands.insert_resource(Self::new(&render_device, &pipeline_cache, &asset_server));
    }
}

/// The node that will execute the compute shader.
/// Updates `ComputeNodeState<S>` in the `RenderWorld`.
#[derive(Component, Clone)]
pub struct ComputeNode<S: ComputeShader> {
    /// Current status of the compute node.
    pub status: ComputeNodeState,
    /// Reported status of the compute node.
    pub reported: ComputeNodeState,
    /// Count of how many times this compute node has run.
    pub count: usize,
    /// Limit to the number of times the compute node can run.
    pub limit: usize,
    pub _marker: PhantomData<S>,
}
impl<S: ComputeShader> Default for ComputeNode<S> {
    fn default() -> Self {
        Self {
            status: ComputeNodeState::default(),
            reported: ComputeNodeState::default(),
            count: 0,
            limit: 0,
            _marker: PhantomData,
        }
    }
}
impl<S: ComputeShader> ComputeNode<S> {
    /// Check pipeline load state.
    fn next_status(
        &mut self,
        pipeline: &ComputePipeline<S>,
        pipeline_cache: &PipelineCache,
    ) -> ComputeNodeState {
        let pipeline_state = pipeline_cache.get_compute_pipeline_state(pipeline.pipeline);
        match pipeline_state {
            CachedPipelineState::Creating(_) | CachedPipelineState::Queued => {
                return ComputeNodeState::Loading;
            }
            CachedPipelineState::Err(_) => {
                return ComputeNodeState::Error;
            }
            _ => {}
        }
        match self.status {
            ComputeNodeState::Loading => ComputeNodeState::Running,
            ComputeNodeState::Running => {
                self.count += 1;
                if self.limit > 0 && self.count >= self.limit {
                    ComputeNodeState::Complete
                } else {
                    ComputeNodeState::Running
                }
            }
            ComputeNodeState::Complete => ComputeNodeState::Complete,
            _ => ComputeNodeState::Error,
        }
    }

    /// Custom extraction function to extract node data from Main to Render world.
    /// We cannot use standard ExtractComponent because we must also remove the bind group
    /// so it is prepared again with the new input data.
    fn extract_nodes(
        mut commands: Commands,
        nodes: Extract<Query<(RenderEntity, Ref<ComputeNode<S>>, S::QueryData), S::QueryFilter>>,
        mut removed: Extract<RemovedComponents<S>>,
        render_entities: Extract<Query<RenderEntity>>,
    ) {
        // Clear removed entities.
        for entity in removed.read() {
            if let Ok(e) = render_entities.get(entity) {
                commands
                    .entity(e)
                    .remove::<(S, ComputeNode<S>, ComputeNodeBindGroup<S>)>();
            }
        }
        // Update changed data.
        for (entity, node, shader) in &nodes {
            let Some(extracted_shader) = S::extract_component(shader) else {
                commands
                    .entity(entity)
                    .remove::<(S, ComputeNode<S>, ComputeNodeBindGroup<S>)>();
                continue;
            };
            commands
                .entity(entity)
                .insert((extracted_shader, node.into_inner().clone()))
                .remove::<ComputeNodeBindGroup<S>>();
        }
    }

    /// Notify the main world when the status changes.
    fn notify(mut nodes: Query<(&MainEntity, &mut ComputeNode<S>)>, mut world: ResMut<MainWorld>) {
        for (main, mut node) in &mut nodes {
            if node.status == node.reported {
                continue;
            }
            node.reported = node.status;
            let entity = main.id();
            if world.get_entity(entity).is_err() {
                continue;
            }
            match node.status {
                ComputeNodeState::Running => world.trigger(ComputeReady::<S> {
                    entity,
                    _marker: PhantomData,
                }),
                ComputeNodeState::Complete => world.trigger(ComputeComplete::<S> {
                    entity,
                    _marker: PhantomData,
                }),
                _ => {}
            }
        }
    }

    /// Run the compute node.
    fn update(
        pipeline: Res<ComputePipeline<S>>,
        pipeline_cache: Res<PipelineCache>,
        mut nodes: Query<(&mut Self, &S, &ComputeNodeBindGroup<S>)>,
        mut ctx: RenderContext,
    ) {
        for (mut node, shader, bind_group) in nodes.iter_mut() {
            node.status = node.next_status(&pipeline, &pipeline_cache);

            match node.status {
                ComputeNodeState::Running => {
                    if let Some(pipeline) = pipeline_cache.get_compute_pipeline(pipeline.pipeline) {
                        let workgroup_count = shader.workgroup_count();
                        let mut pass =
                            ctx.command_encoder()
                                .begin_compute_pass(&ComputePassDescriptor {
                                    label: Some(S::unique_name()),
                                    ..Default::default()
                                });
                        pass.set_bind_group(0, &bind_group.bind_group, &[]);
                        pass.set_pipeline(pipeline);
                        pass.dispatch_workgroups(
                            workgroup_count.x,
                            workgroup_count.y,
                            workgroup_count.z,
                        );
                    }
                }
                _ => {}
            }
        }
    }
}

/// Enum representing possible compute node states.
#[derive(Default, Copy, Clone, PartialEq, Eq, Debug, Hash)]
pub enum ComputeNodeState {
    #[default]
    Loading,
    Running,
    Complete,
    Error,
}

/// STores the bind groups for each compute node.
#[derive(Component, Clone, Debug)]
pub struct ComputeNodeBindGroup<S> {
    bind_group: BindGroup,
    _marker: PhantomData<S>,
}
impl<S: ComputeShader> ComputeNodeBindGroup<S> {
    fn prepare_bind_groups(
        mut commands: Commands,
        nodes: Query<(Entity, &S), Without<ComputeNodeBindGroup<S>>>,
        pipeline: Res<ComputePipeline<S>>,
        pipeline_cache: Res<PipelineCache>,
        render_device: Res<RenderDevice>,
        fallback_buffer: Res<FallbackBuffer>,
        shader_buffer_assets: Res<RenderAssets<GpuShaderBuffer>>,
        param: StaticSystemParam<<S as AsBindGroup>::Param>,
    ) {
        let param = &mut param.into_inner();
        for (entity, node) in nodes.iter() {
            // info!("prepare_bind_groups");
            if let Ok(bind_group) = node.as_bind_group(
                &pipeline.layout,
                &render_device,
                &pipeline_cache,
                &fallback_buffer,
                &shader_buffer_assets,
                param,
            ) {
                // info!("prepare_bind_groups done");
                commands.entity(entity).insert(Self {
                    bind_group: bind_group.bind_group,
                    _marker: PhantomData,
                });
            }
        }
    }
}

/// Notifies compute nodes when the compute pipeline is ready.
#[derive(EntityEvent)]
pub struct ComputeReady<S: ComputeShader> {
    pub entity: Entity,
    _marker: PhantomData<S>,
}

/// Notifies compute nodes when the compute pipeline is ready.
#[derive(EntityEvent)]
pub struct ComputeComplete<S: ComputeShader> {
    pub entity: Entity,
    _marker: PhantomData<S>,
}
