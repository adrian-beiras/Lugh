//! Logo de Lugh: un casco espartano (corintio) sin cresta, visto de frente,
//! blanco y minimalista sobre un cuadrado rojo redondeado. Se define una vez como figura en coordenadas
//! unitarias (0..1) y se rasteriza con antialiasing tanto para el icono de la
//! ventana como para la barra lateral.

const RED: [f32; 3] = [184.0, 50.0, 42.0];

/// Distancia de `p` al segmento `a`-`b`.
fn seg(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    ((p.0 - a.0 - t * dx).powi(2) + (p.1 - a.1 - t * dy).powi(2)).sqrt()
}

fn dist(a: (f32, f32), b: (f32, f32)) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

/// ¿Es blanco (parte del casco) el punto `(u, v)`? Vista frontal.
fn helmet(u: f32, v: f32) -> bool {
    let x = (u - 0.5).abs(); // simétrico respecto al eje vertical
    let p = (x, v);

    // Contorno: cúpula redonda y laterales casi rectos hasta la barbilla,
    // con la esquina inferior redondeada.
    let dome = v <= 0.52 && (x / 0.30).powi(2) + ((v - 0.52) / 0.34).powi(2) <= 1.0;
    let lower = (0.52..=0.84).contains(&v)
        && x <= 0.30 - (v - 0.52) * 0.15
        && !(x > 0.19 && v > 0.78 && dist(p, (0.19, 0.78)) > 0.06);
    let outline = dome || lower;

    // Abertura en "T": ojos en almendra, rasgados hacia fuera...
    let t = (x - 0.04) / 0.19;
    let eye = (0.0..=1.0).contains(&t) && {
        let centre = 0.53 - t * 0.05;
        let half = 0.054 * (1.0 - t.powf(1.8)).max(0.0).sqrt();
        (v - centre).abs() <= half
    };
    // ...unidos a la ranura vertical entre las carrilleras.
    let slit = v >= 0.52 && x <= 0.058 + (v - 0.62).max(0.0) * 0.12;
    // El nasal baja por el centro entre los ojos.
    let nasal = seg(p, (0.0, 0.4), (0.0, 0.665)) <= 0.03;

    outline && !((eye || slit) && !nasal)
}

/// Cuadrado rojo redondeado con el casco en blanco, `n`×`n` RGBA (sin premultiplicar).
pub fn rgba(n: u32) -> Vec<u8> {
    const SS: u32 = 4; // supermuestreo por eje
    let mut out = Vec::with_capacity((n * n * 4) as usize);
    let nf = n as f32;
    let rad = 0.22;
    for y in 0..n {
        for x in 0..n {
            let (mut inside, mut white) = (0.0, 0.0);
            for sy in 0..SS {
                for sx in 0..SS {
                    let u = (x as f32 + (sx as f32 + 0.5) / SS as f32) / nf;
                    let v = (y as f32 + (sy as f32 + 0.5) / SS as f32) / nf;
                    let cu = u.clamp(rad, 1.0 - rad);
                    let cv = v.clamp(rad, 1.0 - rad);
                    if (u - cu).powi(2) + (v - cv).powi(2) <= rad * rad {
                        inside += 1.0;
                        if helmet(u, v) {
                            white += 1.0;
                        }
                    }
                }
            }
            let total = (SS * SS) as f32;
            let alpha = inside / total;
            let w = if inside > 0.0 { white / inside } else { 0.0 };
            let mix = |c: f32| (c * (1.0 - w) + 255.0 * w).round() as u8;
            out.extend_from_slice(&[mix(RED[0]), mix(RED[1]), mix(RED[2]), (alpha * 255.0).round() as u8]);
        }
    }
    out
}
