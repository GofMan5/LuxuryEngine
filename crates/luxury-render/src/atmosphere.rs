//! Procedural Day/Night Rayleigh-Mie sky & cloud evaluation for 3D outdoor scenes.

/// Parameters driving the analytical 24-hour sky dome and cloud layer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DayNightParams {
    /// Solar local time in hours `[0.0, 24.0)` (`6.0` sunrise, `12.0` noon, `18.0` sunset).
    pub time_of_day_hours: f32,
    /// Horizontal solar arc azimuth rotation around `+Y` (radians).
    pub sun_azimuth_rad: f32,
    /// Cloud coverage factor in `[0.0, 1.0]`.
    pub cloud_coverage: f32,
    /// Wind scroll speed multiplier for 2.5D FBM clouds.
    pub cloud_speed: f32,
    /// Atmospheric aerosol turbidity `[1.0, 8.0]`.
    pub turbidity: f32,
}

impl Default for DayNightParams {
    fn default() -> Self {
        Self {
            time_of_day_hours: 12.0,
            sun_azimuth_rad: 0.45,
            cloud_coverage: 0.45,
            cloud_speed: 1.0,
            turbidity: 2.0,
        }
    }
}

/// Instantaneous lighting and sky gradient derived from [`DayNightParams`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EvaluatedSky {
    /// Unit vector pointing towards the active primary celestial light (sun or moon).
    pub sun_direction: [f32; 3],
    /// Linear directional radiance color.
    pub sun_color: [f32; 3],
    pub sky_zenith: [f32; 3],
    pub sky_horizon: [f32; 3],
    pub sky_ground: [f32; 3],
    pub fog_color: [f32; 3],
    pub ambient: f32,
    pub is_night: bool,
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 1e-6 && len.is_finite() {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        [0.0, 1.0, 0.0]
    }
}

/// Evaluates physically inspired Rayleigh + Mie twilight/day/night colors and sun vector.
pub fn evaluate_day_night_sky(params: &DayNightParams) -> EvaluatedSky {
    let hour = params.time_of_day_hours.rem_euclid(24.0);
    // Maps 6h -> 0 deg elevation (sunrise), 12h -> +90 deg, 18h -> 0 deg (sunset), 0h -> -90 deg.
    let solar_angle = ((hour - 6.0) / 24.0) * std::f32::consts::TAU;
    let raw_y = solar_angle.sin();
    let horiz = solar_angle.cos();
    let (az_s, az_c) = params.sun_azimuth_rad.sin_cos();
    let raw_sun = normalize3([horiz * az_c, raw_y, horiz * az_s]);

    let is_night = raw_y < -0.04;
    let sun_direction = if is_night {
        // Moon light from upper opposite hemisphere (keeps shadow projection stable).
        normalize3([-raw_sun[0], (-raw_sun[1]).max(0.18), -raw_sun[2]])
    } else {
        normalize3([raw_sun[0], raw_sun[1].max(0.08), raw_sun[2]])
    };

    let day_t = ((raw_y + 0.08) / 0.55).clamp(0.0, 1.0);
    let golden_t = (1.0 - (raw_y.abs() / 0.28).clamp(0.0, 1.0)).powf(1.6);
    let turb = ((params.turbidity - 1.0) / 7.0).clamp(0.0, 1.0);

    let night_zenith = [0.012, 0.022, 0.055];
    let night_horizon = [0.028, 0.045, 0.095];
    let day_zenith = lerp3([0.08, 0.24, 0.62], [0.16, 0.30, 0.56], turb);
    let day_horizon = lerp3([0.52, 0.70, 0.90], [0.68, 0.72, 0.80], turb);

    let golden_horizon = [0.95, 0.44, 0.16];
    let golden_zenith = [0.22, 0.24, 0.46];

    let base_zenith = lerp3(night_zenith, day_zenith, day_t);
    let base_horizon = lerp3(night_horizon, day_horizon, day_t);

    let sky_zenith = lerp3(base_zenith, golden_zenith, golden_t * 0.75);
    let sky_horizon = lerp3(base_horizon, golden_horizon, golden_t * 0.85);
    let sky_ground = lerp3([0.015, 0.018, 0.025], [0.12, 0.11, 0.09], day_t);
    let fog_color = lerp3(sky_horizon, [0.88, 0.55, 0.34], golden_t * 0.4);

    let sun_color = if is_night {
        [0.14, 0.19, 0.32]
    } else {
        lerp3(
            [1.0, 0.52, 0.20],
            [1.0, 0.96, 0.89],
            (raw_y / 0.45).clamp(0.0, 1.0),
        )
    };
    let ambient = 0.08 + day_t * 0.24;

    EvaluatedSky {
        sun_direction,
        sun_color,
        sky_zenith,
        sky_horizon,
        sky_ground,
        fog_color,
        ambient,
        is_night,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn day_sunset_and_night_evaluation_produces_distinct_physical_gradients() {
        let noon = evaluate_day_night_sky(&DayNightParams {
            time_of_day_hours: 12.0,
            ..Default::default()
        });
        assert!(!noon.is_night);
        assert!(noon.sun_direction[1] > 0.9);
        assert!(noon.sky_zenith[2] > noon.sky_zenith[0]);

        let sunset = evaluate_day_night_sky(&DayNightParams {
            time_of_day_hours: 18.0,
            ..Default::default()
        });
        assert!(!sunset.is_night);
        assert!(
            sunset.sky_horizon[0] > sunset.sky_horizon[2],
            "sunset horizon must warm towards red/orange: {:?}",
            sunset.sky_horizon
        );

        let midnight = evaluate_day_night_sky(&DayNightParams {
            time_of_day_hours: 0.0,
            ..Default::default()
        });
        assert!(midnight.is_night);
        assert!(midnight.ambient < noon.ambient);
        assert!(midnight.sun_color[2] > midnight.sun_color[0]);
    }
}
