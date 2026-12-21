//! Compile-time/per-frame Render Graph with dead-pass culling, lifetime-based
//! transient texture aliasing, and hardware GPU timestamp profiling (`profiler`).

pub mod profiler;

use std::collections::{HashMap, HashSet};

pub use profiler::{GpuFrameProfile, GpuTimestampProfiler, PassTiming};

/// Handle to a virtual transient texture declared inside [`RenderGraph`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GraphTextureId(pub usize);

/// Key identifying physical compatibility for transient VRAM aliasing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TexturePoolKey {
    pub width: u32,
    pub height: u32,
    pub format: wgpu::TextureFormat,
    pub sample_count: u32,
    pub usage: wgpu::TextureUsages,
}

/// Descriptor for a graph-managed transient render attachment or storage texture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransientTextureDesc {
    pub label: &'static str,
    pub width: u32,
    pub height: u32,
    pub format: wgpu::TextureFormat,
    pub sample_count: u32,
    pub usage: wgpu::TextureUsages,
}

impl TransientTextureDesc {
    pub fn key(&self) -> TexturePoolKey {
        TexturePoolKey {
            width: self.width,
            height: self.height,
            format: self.format,
            sample_count: self.sample_count,
            usage: self.usage,
        }
    }

    /// Estimated uncompressed VRAM footprint in bytes for lifetime aliasing savings reports.
    pub fn estimated_bytes(&self) -> u64 {
        let bpp = self
            .format
            .block_copy_size(Some(wgpu::TextureAspect::All))
            .map_or(4, u64::from);
        u64::from(self.width.max(1))
            * u64::from(self.height.max(1))
            * u64::from(self.sample_count.max(1))
            * bpp
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassKind {
    Render,
    Compute,
}

#[derive(Debug, Clone)]
pub struct GraphPassDecl {
    pub name: &'static str,
    pub kind: PassKind,
    pub reads: Vec<GraphTextureId>,
    pub writes: Vec<GraphTextureId>,
    pub has_side_effect: bool,
}

/// Mutable declarative frame graph builder.
#[derive(Default, Debug, Clone)]
pub struct RenderGraph {
    textures: Vec<TransientTextureDesc>,
    passes: Vec<GraphPassDecl>,
}

impl RenderGraph {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn create_texture(&mut self, desc: TransientTextureDesc) -> GraphTextureId {
        let id = GraphTextureId(self.textures.len());
        self.textures.push(desc);
        id
    }

    pub fn add_pass(
        &mut self,
        name: &'static str,
        kind: PassKind,
        reads: &[GraphTextureId],
        writes: &[GraphTextureId],
        has_side_effect: bool,
    ) -> usize {
        let id = self.passes.len();
        self.passes.push(GraphPassDecl {
            name,
            kind,
            reads: reads.to_vec(),
            writes: writes.to_vec(),
            has_side_effect,
        });
        id
    }

    /// Compiles the declared passes: prunes dead passes, resolves execution order,
    /// and aliases non-overlapping compatible transient textures onto shared physical slots.
    pub fn compile(&self) -> CompiledRenderGraph {
        let pass_count = self.passes.len();
        let tex_count = self.textures.len();
        let mut writers: HashMap<GraphTextureId, Vec<usize>> = HashMap::new();
        for (p_idx, pass) in self.passes.iter().enumerate() {
            for &tex in &pass.writes {
                writers.entry(tex).or_default().push(p_idx);
            }
        }

        // Backwards reachability from side-effect passes (e.g. Tonemap / Overlay / Swapchain).
        let mut live_pass = vec![false; pass_count];
        let mut stack: Vec<usize> = self
            .passes
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.has_side_effect.then_some(i))
            .collect();
        while let Some(p_idx) = stack.pop() {
            if live_pass[p_idx] {
                continue;
            }
            live_pass[p_idx] = true;
            for &tex in &self.passes[p_idx].reads {
                if let Some(prods) = writers.get(&tex) {
                    for &prod_idx in prods {
                        if prod_idx < p_idx && !live_pass[prod_idx] {
                            stack.push(prod_idx);
                        }
                    }
                }
            }
        }

        let live_passes: Vec<GraphPassDecl> = self
            .passes
            .iter()
            .enumerate()
            .filter(|&(i, _)| live_pass[i])
            .map(|(_, p)| p.clone())
            .collect();

        // Compute exact `[first_use..=last_use]` pass intervals per referenced texture.
        let mut first_use = vec![usize::MAX; tex_count];
        let mut last_use = vec![0usize; tex_count];
        for (exec_idx, pass) in live_passes.iter().enumerate() {
            for &tex in pass.reads.iter().chain(pass.writes.iter()) {
                if tex.0 < tex_count {
                    first_use[tex.0] = first_use[tex.0].min(exec_idx);
                    last_use[tex.0] = last_use[tex.0].max(exec_idx);
                }
            }
        }

        // Assign physical slots using greedy interval coloring per `TexturePoolKey`.
        let mut slots_by_key: HashMap<TexturePoolKey, Vec<(usize, usize)>> = HashMap::new();
        let mut physical_descs: Vec<TransientTextureDesc> = Vec::new();
        let mut physical_slot_by_key_idx: HashMap<(TexturePoolKey, usize), usize> = HashMap::new();
        let mut texture_to_physical: HashMap<GraphTextureId, usize> = HashMap::new();
        let mut virtual_bytes = 0u64;
        let mut live_tex_set = HashSet::new();

        for tex_idx in 0..tex_count {
            if first_use[tex_idx] == usize::MAX {
                continue;
            }
            let tid = GraphTextureId(tex_idx);
            live_tex_set.insert(tid);
            let desc = self.textures[tex_idx];
            virtual_bytes = virtual_bytes.saturating_add(desc.estimated_bytes());
            let key = desc.key();
            let start = first_use[tex_idx];
            let end = last_use[tex_idx];

            let intervals = slots_by_key.entry(key).or_default();
            let chosen_local = intervals
                .iter()
                .position(|&(_prev_start, prev_end)| prev_end < start);
            let physical_id = if let Some(local_idx) = chosen_local {
                intervals[local_idx] = (start, end);
                physical_slot_by_key_idx[&(key, local_idx)]
            } else {
                let local_idx = intervals.len();
                intervals.push((start, end));
                let phys_id = physical_descs.len();
                physical_descs.push(desc);
                physical_slot_by_key_idx.insert((key, local_idx), phys_id);
                phys_id
            };
            texture_to_physical.insert(tid, physical_id);
        }

        let physical_bytes: u64 = physical_descs
            .iter()
            .map(TransientTextureDesc::estimated_bytes)
            .sum();
        let aliased_savings_bytes = virtual_bytes.saturating_sub(physical_bytes);

        CompiledRenderGraph {
            live_passes,
            physical_descs,
            texture_to_physical,
            virtual_bytes,
            physical_bytes,
            aliased_savings_bytes,
        }
    }
}

/// Compiled frame graph with pruned dead passes and aliased physical transient textures.
#[derive(Debug, Clone)]
pub struct CompiledRenderGraph {
    pub live_passes: Vec<GraphPassDecl>,
    pub physical_descs: Vec<TransientTextureDesc>,
    pub texture_to_physical: HashMap<GraphTextureId, usize>,
    pub virtual_bytes: u64,
    pub physical_bytes: u64,
    pub aliased_savings_bytes: u64,
}

impl CompiledRenderGraph {
    pub fn physical_slot_of(&self, id: GraphTextureId) -> Option<usize> {
        self.texture_to_physical.get(&id).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_graph_culls_dead_passes_and_aliases_disjoint_textures() {
        let mut graph = RenderGraph::new();
        let desc = TransientTextureDesc {
            label: "hdr_temp",
            width: 1280,
            height: 720,
            format: wgpu::TextureFormat::Rgba16Float,
            sample_count: 1,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        };
        let t_dead = graph.create_texture(desc);
        let t_a = graph.create_texture(desc);
        let t_b = graph.create_texture(desc);
        let t_c = graph.create_texture(desc);

        graph.add_pass("unused_debug", PassKind::Render, &[], &[t_dead], false);
        graph.add_pass("pass_1", PassKind::Render, &[], &[t_a], false);
        graph.add_pass("pass_2", PassKind::Render, &[t_a], &[t_b], false);
        // t_a died at pass_2 (`exec_idx = 1`), so pass_3's t_c (`first_use = 2`) reuses t_a's physical slot!
        graph.add_pass("pass_3_tonemap", PassKind::Render, &[t_b], &[t_c], true);

        let compiled = graph.compile();
        assert_eq!(compiled.live_passes.len(), 3);
        assert!(
            compiled
                .live_passes
                .iter()
                .all(|p| p.name != "unused_debug")
        );
        assert_eq!(compiled.physical_descs.len(), 2);
        assert_eq!(
            compiled.physical_slot_of(t_a),
            compiled.physical_slot_of(t_c)
        );
        assert_ne!(
            compiled.physical_slot_of(t_a),
            compiled.physical_slot_of(t_b)
        );
        assert!(compiled.aliased_savings_bytes > 0);
    }
}
