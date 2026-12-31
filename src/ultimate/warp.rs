//! Screen warp for the hyper combos (render only): a Core2d pass that bends
//! the finished world image, below the UI, through up to sixteen lenses and
//! grades its colours (`warp.wgsl`).
//!
//! Combo renderers ask for effects afresh every frame through [`Warp`]
//! (positions in render space, sizes in world units). Shock rings run by
//! themselves once started, so they outlive the combo. Nothing here is read
//! by the simulation.
use bevy::prelude::*;
use bevy::{
    core_pipeline::{
        core_2d::graph::{Core2d, Node2d},
        FullscreenShader,
    },
    ecs::query::QueryItem,
    render::{
        extract_component::{
            ComponentUniforms, DynamicUniformIndex, ExtractComponent, ExtractComponentPlugin, UniformComponentPlugin,
        },
        render_graph::{NodeRunError, RenderGraphContext, RenderGraphExt, RenderLabel, ViewNode, ViewNodeRunner},
        extract_resource::{ExtractResource, ExtractResourcePlugin},
        render_asset::RenderAssets,
        render_resource::{
            binding_types::{sampler, texture_2d, uniform_buffer},
            *,
        },
        renderer::{RenderContext, RenderDevice},
        texture::{FallbackImage, GpuImage},
        view::ViewTarget,
        RenderApp, RenderStartup,
    },
};

const MAX: usize = 16;

/// A sheet of disturbed water laid over the world: the picture behind it is
/// refracted along the surface's slope (B along, A across, 0.5 = flat).
/// Driven by `wakefx`.
#[derive(Resource, Clone, Default, ExtractResource)]
pub(crate) struct Water {
    pub field: Option<Handle<Image>>,
    pub centre: Vec2,
    pub dir: Vec2,
    pub size: Vec2,
    /// Greatest shift, in world units.
    pub strength: f32,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Kind {
    /// An expanding refraction ring; `aux` = its width.
    Shock = 0,
    /// Magnifies (strength > 0) or pinches (< 0).
    Lens = 1,
    Haze = 2,
    /// Strength in radians.
    Swirl = 3,
    /// Broken-glass facets; `aux` = facet size.
    Crystal = 4,
    /// A door: shows the picture from somewhere else.
    Gate = 5,
}

struct Lens {
    kind: Kind,
    at: Vec2,
    radius: f32,
    strength: f32,
    aux: f32,
    /// Gate: which way it faces, and where it looks.
    face: f32,
    look: Option<Vec2>,
}

struct Ring {
    at: Vec2,
    age: f32,
    life: f32,
    radius: f32,
    strength: f32,
    width: f32,
}

/// What the combos want done to the picture this frame.
#[derive(Resource, Default)]
pub(super) struct Warp {
    lenses: Vec<Lens>,
    rings: Vec<Ring>,
    tint: Vec4,
    vignette: f32,
    flash: f32,
    split: f32,
}

impl Warp {
    pub fn lens(&mut self, kind: Kind, at: Vec2, radius: f32, strength: f32, aux: f32) {
        if radius > 1.0 && strength.abs() > 0.001 {
            self.lenses.push(Lens { kind, at, radius, strength, aux, face: 0.0, look: None });
        }
    }
    /// An oval door at `at` facing `face` (its short axis, `squash` of its
    /// half-width `radius`), through which one sees the picture at `look`.
    pub fn gate(&mut self, at: Vec2, radius: f32, squash: f32, face: f32, look: Option<Vec2>) {
        self.lenses.push(Lens { kind: Kind::Gate, at, radius, strength: squash, aux: 0.0, face, look });
    }
    /// Start a self-running shock ring growing to `radius` over `life`.
    pub fn shock(&mut self, at: Vec2, radius: f32, life: f32, strength: f32) {
        self.rings.push(Ring { at, age: 0.0, life, radius, strength, width: (radius * 0.12).clamp(24.0, 130.0) });
    }
    /// Pull the picture toward one colour (0..1) and darken its corners.
    pub fn grade(&mut self, tint: Vec3, amount: f32, vignette: f32) {
        if amount >= self.tint.w {
            self.tint = tint.extend(amount.clamp(0.0, 1.0));
        }
        self.vignette = self.vignette.max(vignette);
    }
    /// Brief additive flash in the grade's colour.
    pub fn flash(&mut self, amount: f32) {
        self.flash = self.flash.max(amount);
    }
    /// Colour fringes toward the screen edges, in pixels.
    pub fn split(&mut self, px: f32) {
        self.split = self.split.max(px);
    }
}

#[derive(Component, Clone, Copy, ExtractComponent, ShaderType)]
struct WarpView {
    viewport: Vec4,
    screen: Vec4,
    tint: Vec4,
    misc: Vec4,
    lens: [Vec4; MAX],
    kind: [Vec4; MAX],
    /// Water sheet: its centre and its size (along, across) in px.
    water: Vec4,
    /// Its axis on screen (unit), strength in px, on/off.
    water_axis: Vec4,
}

pub(super) fn build(app: &mut App) {
    app.init_resource::<Warp>().init_resource::<Water>().add_systems(
        PostUpdate,
        prepare
            .after(bevy::camera::CameraUpdateSystems)
            .after(bevy::transform::TransformSystems::Propagate),
    );
    if app.get_sub_app(RenderApp).is_none() {
        return;
    }
    app.add_plugins((ExtractResourcePlugin::<Water>::default(), ExtractComponentPlugin::<WarpView>::default(), UniformComponentPlugin::<WarpView>::default()));
    app.sub_app_mut(RenderApp)
        .add_systems(RenderStartup, init)
        .add_render_graph_node::<ViewNodeRunner<WarpNode>>(Core2d, WarpLabel)
        .add_render_graph_edges(Core2d, (Node2d::Tonemapping, WarpLabel, Node2d::EndMainPassPostProcessing));
}

#[allow(clippy::type_complexity)]
fn prepare(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut warp: ResMut<Warp>,
    water: Res<Water>,
    cameras: Query<
        (Entity, &Camera, &GlobalTransform, Has<WarpView>),
        Or<(With<crate::starfield::PrimaryCamera>, With<crate::splitscreen::PaneCamera>)>,
    >,
) {
    let w = &mut *warp;
    let dt = time.delta_secs().min(0.05);
    let mut lenses = std::mem::take(&mut w.lenses);
    // Rings first: they are the punch, so they never lose their slot.
    let mut all: Vec<Lens> = Vec::new();
    w.rings.retain_mut(|r| {
        r.age += dt;
        let k = r.age / r.life;
        if k >= 1.0 {
            return false;
        }
        all.push(Lens {
            kind: Kind::Shock,
            at: r.at,
            radius: r.radius * (1.0 - (1.0 - k).powi(3)),
            strength: r.strength * (1.0 - k).powf(1.4),
            aux: r.width * (0.5 + k),
            face: 0.0,
            look: None,
        });
        true
    });
    all.append(&mut lenses);
    all.truncate(MAX);
    let (tint, vignette, flash, split) = (w.tint, w.vignette, w.flash, w.split);
    (w.tint, w.vignette, w.flash, w.split) = (Vec4::ZERO, 0.0, 0.0, 0.0);
    let wet = water.field.is_some() && water.strength > 0.01;
    let idle = !wet && all.is_empty() && tint.w <= 0.001 && vignette <= 0.001 && flash <= 0.001 && split <= 0.01;
    for (e, cam, xf, had) in &cameras {
        let view = (|| {
            if idle || !cam.is_active {
                return None;
            }
            let size = cam.logical_target_size()?;
            let rect = cam.logical_viewport_rect()?;
            if size.min_element() <= 0.0 || rect.size().min_element() <= 0.0 {
                return None;
            }
            let eye = xf.translation().truncate();
            let project = |p: Vec2| cam.world_to_viewport(xf, p.extend(0.0)).ok();
            // Pixels per world unit.
            let px = project(eye)?.distance(project(eye + Vec2::X * 100.0)?) / 100.0;
            let mut v = WarpView {
                viewport: Vec4::new(rect.min.x, rect.min.y, rect.max.x, rect.max.y),
                screen: Vec4::new(size.x, size.y, time.elapsed_secs_wrapped(), all.len() as f32),
                tint,
                misc: Vec4::new(vignette, flash, split, 0.0),
                lens: [Vec4::ZERO; MAX],
                kind: [Vec4::ZERO; MAX],
                water: Vec4::ZERO,
                water_axis: Vec4::ZERO,
            };
            if wet {
                let at = project(crate::physics::nearest_image(water.centre, eye))?;
                v.water = Vec4::new(at.x, at.y, water.size.x * px, water.size.y * px);
                v.water_axis = Vec4::new(water.dir.x, -water.dir.y, water.strength * px, 1.0);
            }
            for (i, l) in all.iter().enumerate() {
                let at = project(crate::physics::nearest_image(l.at, eye))?;
                let strength = if matches!(l.kind, Kind::Swirl) { l.strength } else { l.strength * px };
                v.lens[i] = Vec4::new(at.x, at.y, l.radius * px, strength);
                v.kind[i] = Vec4::new(l.kind as u8 as f32, l.aux * px, 0.0, 0.0);
                if matches!(l.kind, Kind::Gate) {
                    // Off screen there is nothing to show: a dark void.
                    let seen = l.look.and_then(|p| project(crate::physics::nearest_image(p, eye))).filter(|p| rect.contains(*p));
                    let shift = seen.map_or(Vec2::ZERO, |p| p - at);
                    v.lens[i].w = if seen.is_some() { l.strength } else { -l.strength };
                    v.kind[i] = Vec4::new(l.kind as u8 as f32, -l.face, shift.x, shift.y);
                }
            }
            Some(v)
        })();
        if let Some(v) = view {
            commands.entity(e).insert(v);
        } else if had {
            commands.entity(e).try_remove::<WarpView>();
        }
    }
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, RenderLabel)]
struct WarpLabel;
#[derive(Default)]
struct WarpNode;
#[derive(Resource)]
struct WarpPipeline {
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
        "Hyper warp",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
                uniform_buffer::<WarpView>(true),
                texture_2d(TextureSampleType::Float { filterable: true }),
            ),
        ),
    );
    let id = cache.queue_render_pipeline(RenderPipelineDescriptor {
        label: Some("Hyper warp".into()),
        layout: vec![layout.clone()],
        vertex: fullscreen.to_vertex_state(),
        fragment: Some(FragmentState {
            shader: assets.load("shaders/warp.wgsl"),
            targets: vec![Some(ColorTargetState {
                format: TextureFormat::bevy_default(),
                blend: None,
                write_mask: ColorWrites::ALL,
            })],
            ..default()
        }),
        ..default()
    });
    commands.insert_resource(WarpPipeline {
        layout,
        id,
        sampler: device.create_sampler(&SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..default()
        }),
    });
}

impl ViewNode for WarpNode {
    type ViewQuery = (&'static ViewTarget, &'static WarpView, &'static DynamicUniformIndex<WarpView>);
    fn run(
        &self,
        _: &mut RenderGraphContext,
        ctx: &mut RenderContext,
        (target, _, index): QueryItem<Self::ViewQuery>,
        world: &World,
    ) -> Result<(), NodeRunError> {
        let fx = world.resource::<WarpPipeline>();
        let cache = world.resource::<PipelineCache>();
        let Some(pipeline) = cache.get_render_pipeline(fx.id) else { return Ok(()) };
        let Some(binding) = world.resource::<ComponentUniforms<WarpView>>().uniforms().binding() else {
            return Ok(());
        };
        let water = world
            .resource::<Water>()
            .field
            .as_ref()
            .and_then(|h| world.resource::<RenderAssets<GpuImage>>().get(h))
            .map_or(&world.resource::<FallbackImage>().d2.texture_view, |i| &i.texture_view);
        let pass = target.post_process_write();
        let group = ctx.render_device().create_bind_group(
            "Hyper warp",
            &cache.get_bind_group_layout(&fx.layout),
            &BindGroupEntries::sequential((pass.source, &fx.sampler, binding, water)),
        );
        let mut rp = ctx.begin_tracked_render_pass(RenderPassDescriptor {
            label: Some("Hyper warp"),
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
