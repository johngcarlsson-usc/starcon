//! A Core2d pass between tonemapping and UI. All settings are derived
//! afresh per camera, including split-screen viewport offsets.
use super::*;
use bevy::{
    core_pipeline::{
        core_2d::graph::{Core2d, Node2d},
        FullscreenShader,
    },
    ecs::query::QueryItem,
    render::{
        extract_component::{
            ComponentUniforms, DynamicUniformIndex, ExtractComponent, ExtractComponentPlugin,
            UniformComponentPlugin,
        },
        render_graph::{
            NodeRunError, RenderGraphContext, RenderGraphExt, RenderLabel, ViewNode, ViewNodeRunner,
        },
        render_resource::{
            binding_types::{sampler, texture_2d, uniform_buffer},
            *,
        },
        renderer::{RenderContext, RenderDevice},
        view::ViewTarget,
        RenderApp, RenderStartup,
    },
};

#[derive(Component, Clone, Copy, ExtractComponent, ShaderType)]
struct CutView {
    // Logical pixel coordinates, with Y down.
    line: Vec4,
    viewport: Vec4,
    screen: Vec4,
    timing: Vec4,
}

pub(super) fn build(app: &mut App) {
    if app.get_sub_app(RenderApp).is_none() {
        return;
    }
    app.add_plugins((
        ExtractComponentPlugin::<CutView>::default(),
        UniformComponentPlugin::<CutView>::default(),
    ))
    .add_systems(
        PostUpdate,
        prepare
            .after(bevy::camera::CameraUpdateSystems)
            .after(bevy::transform::TransformSystems::Propagate),
    );
    let render = app.sub_app_mut(RenderApp);
    render
        .add_systems(RenderStartup, init)
        .add_render_graph_node::<ViewNodeRunner<CutNode>>(Core2d, CutLabel)
        .add_render_graph_edges(
            Core2d,
            (
                Node2d::Tonemapping,
                CutLabel,
                Node2d::EndMainPassPostProcessing,
            ),
        );
}

fn prepare(
    mut commands: Commands,
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    cameras: Query<
        (
            Entity,
            &Camera,
            &GlobalTransform,
            Has<CutView>,
            Has<crate::splitscreen::PaneCamera>,
        ),
        Or<(
            With<crate::starfield::PrimaryCamera>,
            With<crate::splitscreen::PaneCamera>,
        )>,
    >,
    mut prompt: Local<Option<Entity>>,
) {
    let slash = state
        .slash
        .filter(|_| matches!(state.phase, DaggerMark | DaggerCut));
    let warning = state.phase == DaggerMark;
    if warning && slash.is_some() {
        prompt.get_or_insert_with(|| {
            commands
                .spawn((
                    Text::new("DODGE THE RED LINE"),
                    TextFont {
                        font_size: 18.,
                        ..default()
                    },
                    TextShadow::default(),
                    TextLayout::new_with_justify(Justify::Center),
                    Node {
                        position_type: PositionType::Absolute,
                        width: percent(100),
                        bottom: px(8.),
                        ..default()
                    },
                    GlobalZIndex(2),
                ))
                .id()
        });
    } else if let Some(e) = prompt.take() {
        commands.entity(e).try_despawn();
    }
    for (e, cam, xf, was_active, pane) in &cameras {
        let params = (|| {
            let slash = slash.filter(|_| cam.is_active)?;
            let size = cam.logical_target_size()?;
            let rect = cam.logical_viewport_rect()?;
            if size.min_element() <= 0. || rect.size().min_element() <= 0. {
                return None;
            }
            let anchor = if pane {
                slash.anchor
            } else {
                crate::physics::nearest_image(slash.anchor, xf.translation().truncate())
            };
            let project = |p: Vec2| cam.world_to_viewport(xf, p.extend(0.)).ok();
            let a = project(anchor)?;
            let offset = project(anchor + slash.axis * HALF_WIDTH)? - a;
            let dir = offset.try_normalize()?;
            let t = render_phase_t(&state, &clock);
            Some(CutView {
                line: Vec4::new(a.x, a.y, dir.x, dir.y),
                viewport: Vec4::new(rect.min.x, rect.min.y, rect.max.x, rect.max.y),
                screen: Vec4::new(size.x, size.y, offset.length(), rect.size().min_element()),
                timing: Vec4::new(
                    if warning { t / MARK } else { 1. },
                    if warning { 0. } else { t / CUT },
                    (!warning) as u8 as f32,
                    t,
                ),
            })
        })();
        if let Some(settings) = params {
            commands.entity(e).insert(settings);
        } else if was_active {
            commands.entity(e).try_remove::<CutView>();
        }
    }
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, RenderLabel)]
struct CutLabel;
#[derive(Default)]
struct CutNode;
#[derive(Resource)]
struct CutPipeline {
    layout: BindGroupLayoutDescriptor,
    sampler: Sampler,
    id: CachedRenderPipelineId,
}
fn init(
    mut commands: Commands,
    device: Res<RenderDevice>,
    assets: Res<AssetServer>,
    fullscreen: Res<FullscreenShader>,
    cache: Res<PipelineCache>,
) {
    let layout = BindGroupLayoutDescriptor::new(
        "Iaijutsu",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
                uniform_buffer::<CutView>(true),
            ),
        ),
    );
    let id = cache.queue_render_pipeline(RenderPipelineDescriptor {
        label: Some("Iaijutsu".into()),
        layout: vec![layout.clone()],
        vertex: fullscreen.to_vertex_state(),
        fragment: Some(FragmentState {
            shader: assets.load("shaders/iaijutsu.wgsl"),
            targets: vec![Some(ColorTargetState {
                format: TextureFormat::bevy_default(),
                blend: None,
                write_mask: ColorWrites::ALL,
            })],
            ..default()
        }),
        ..default()
    });
    commands.insert_resource(CutPipeline {
        layout,
        id,
        sampler: device.create_sampler(&SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..default()
        }),
    });
}
impl ViewNode for CutNode {
    type ViewQuery = (
        &'static ViewTarget,
        &'static CutView,
        &'static DynamicUniformIndex<CutView>,
    );
    fn run(
        &self,
        _: &mut RenderGraphContext,
        ctx: &mut RenderContext,
        (target, _, index): QueryItem<Self::ViewQuery>,
        world: &World,
    ) -> Result<(), NodeRunError> {
        let fx = world.resource::<CutPipeline>();
        let cache = world.resource::<PipelineCache>();
        let Some(pipeline) = cache.get_render_pipeline(fx.id) else {
            return Ok(());
        };
        let Some(binding) = world
            .resource::<ComponentUniforms<CutView>>()
            .uniforms()
            .binding()
        else {
            return Ok(());
        };
        // Only swap buffers once the pipeline and per-camera data are ready.
        let pass = target.post_process_write();
        let group = ctx.render_device().create_bind_group(
            "Iaijutsu",
            &cache.get_bind_group_layout(&fx.layout),
            &BindGroupEntries::sequential((pass.source, &fx.sampler, binding)),
        );
        let mut rp = ctx.begin_tracked_render_pass(RenderPassDescriptor {
            label: Some("Iaijutsu"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: pass.destination,
                depth_slice: None,
                resolve_target: None,
                ops: Operations::default(),
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        rp.set_render_pipeline(pipeline);
        rp.set_bind_group(0, &group, &[index.index()]);
        rp.draw(0..3, 0..1);
        Ok(())
    }
}
