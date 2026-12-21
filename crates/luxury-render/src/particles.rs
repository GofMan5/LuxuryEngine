//! Instanced 3D billboard particles rendered in the HDR/MSAA depth pass.
use std::io;

pub const MAX_PARTICLES: usize = 4096;
pub(crate) const INITIAL_PARTICLE_CAPACITY: usize = 512;
pub(crate) const PARTICLE_INSTANCE_BYTES: usize = 32;

/// One camera-facing 3D billboard particle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParticleInstance {
    pub position: [f32; 3],
    pub size: f32,
    pub color: [f32; 4],
}

impl ParticleInstance {
    pub fn validate(&self) -> io::Result<()> {
        if !self
            .position
            .iter()
            .chain(self.color.iter())
            .all(|v| v.is_finite())
            || !self.size.is_finite()
            || self.size <= 0.0
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Particle instance contains NaN or non-positive size",
            ));
        }
        Ok(())
    }
}

pub(crate) fn write_particle_bytes(
    particles: &[ParticleInstance],
    out: &mut Vec<u8>,
) -> io::Result<()> {
    if particles.len() > MAX_PARTICLES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Particle batch exceeds MAX_PARTICLES (4096)",
        ));
    }
    out.clear();
    out.reserve(particles.len() * PARTICLE_INSTANCE_BYTES);
    for p in particles {
        p.validate()?;
        for v in p.position.into_iter().chain([p.size]).chain(p.color) {
            out.extend_from_slice(&v.to_ne_bytes());
        }
    }
    Ok(())
}

pub(crate) const PARTICLE_ATTRS: [wgpu::VertexAttribute; 2] = [
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x4,
        offset: 0,
        shader_location: 0,
    },
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x4,
        offset: 16,
        shader_location: 1,
    },
];

pub(crate) fn particle_instance_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: PARTICLE_INSTANCE_BYTES as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &PARTICLE_ATTRS,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn particles_wgsl_validates_and_packs_32_bytes_per_instance() {
        let module = wgpu::naga::front::wgsl::parse_str(include_str!("particles.wgsl")).unwrap();
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap();

        let p = ParticleInstance {
            position: [1.0, 2.0, 3.0],
            size: 0.25,
            color: [1.0, 0.5, 0.1, 0.8],
        };
        let mut out = Vec::new();
        write_particle_bytes(&[p], &mut out).unwrap();
        assert_eq!(out.len(), PARTICLE_INSTANCE_BYTES);
    }
}
