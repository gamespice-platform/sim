//! `GSSimZzSurfaces`: Zombie Zone's surfaces (`ZzMaterials`). What a bullet meets when it strikes a map box, asked once a
//! hit, and the small tiling pictures of the generated surfaces.

use godot::classes::image::Format;
use godot::classes::{CollisionObject3D, FastNoiseLite, Image, Node, RandomNumberGenerator};
use godot::prelude::*;
use std::f64::consts::TAU;

/// A picture's side in pixels.
const SIZE: i32 = 128;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzSurfaces {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimZzSurfaces {
    /// The penetration material of a hit: the hit box's `surface` meta (one body is built of many boxes, so it is on the
    /// shape), else empty. The trace's `material_shape_fn`.
    #[func]
    fn penetration_of(&self, collider: Variant, shape_index: i64) -> StringName {
        crate::calls::hit("GSSimZzSurfaces.penetration_of");
        surface_of(&collider, shape_index)
            .and_then(|mat| penetration(&mat))
            .map(StringName::from)
            .unwrap_or_default()
    }

    /// A surface's picture with its mipmaps: `pattern` drawn in `a` and `b`, `n` tiles a side for `tiles`.
    #[func]
    fn picture(
        &self,
        seed: i64,
        pattern: GString,
        a: Color,
        b: Color,
        n: i64,
    ) -> Option<Gd<Image>> {
        crate::calls::hit("GSSimZzSurfaces.picture");
        let mut image = Image::create(SIZE, SIZE, false, Format::RGB8)?;
        let mut noise = FastNoiseLite::new_gd();
        // A 32-bit hash; the noise keeps it signed, and the generators start from the signed number.
        noise.set_seed(seed as i32);
        noise.set_frequency(0.08);
        Painter {
            a,
            b,
            seed: seed as i32,
            noise,
        }
        .paint(&mut image, &pattern.to_string(), n.max(1) as i32);
        image.generate_mipmaps();
        Some(image)
    }
}

/// The `surface` meta on the shape owner `shape_index` belongs to.
fn surface_of(collider: &Variant, shape_index: i64) -> Option<String> {
    if shape_index < 0 {
        return None;
    }
    let body = collider.try_to::<Gd<CollisionObject3D>>().ok()?;
    let total: i64 = body
        .get_shape_owners()
        .as_slice()
        .iter()
        .map(|&owner| i64::from(body.shape_owner_get_shape_count(owner as u32)))
        .sum();
    if shape_index >= total {
        return None;
    }
    let owner = body.shape_find_owner(shape_index as i32);
    let node = body.shape_owner_get_owner(owner)?.try_cast::<Node>().ok()?;
    node.has_meta("surface")
        .then(|| node.get_meta("surface").stringify().to_string())
}

/// A mat's material for a bullet's penetration (the ids of the `ammo` profiles' `materials`); a mat not here costs the
/// profile's default.
fn penetration(mat: &str) -> Option<&'static str> {
    Some(match mat {
        "glass" | "whiteboard" => "glass",
        "wood" | "wood_floor" | "parquet" | "gym" | "carpet" | "fabric" => "wood",
        "dirt" | "grass" | "sand" | "hedge" | "rubber" => "dirt",
        "concrete" | "stone" | "brick" | "sidewalk" | "asphalt" | "ceiling" | "paint"
        | "plaster" | "tile" | "tile_small" | "tile_check" | "roof" | "chalkboard" => "concrete",
        "metal" | "locker" => "metal",
        _ => return None,
    })
}

fn lerp(a: Color, b: Color, t: f64) -> Color {
    let t = t as f32;
    Color {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

fn darkened(c: Color, by: f64) -> Color {
    let keep = 1.0 - by as f32;
    Color {
        r: c.r * keep,
        g: c.g * keep,
        b: c.b * keep,
        a: c.a,
    }
}

fn lightened(c: Color, by: f64) -> Color {
    let by = by as f32;
    Color {
        r: c.r + (1.0 - c.r) * by,
        g: c.g + (1.0 - c.g) * by,
        b: c.b + (1.0 - c.b) * by,
        a: c.a,
    }
}

/// Lighter for a shade above nothing, darker below it.
fn shaded(c: Color, by: f64) -> Color {
    if by > 0.0 {
        lightened(c, by)
    } else {
        darkened(c, -by)
    }
}

fn each(image: &mut Gd<Image>, mut pixel: impl FnMut(i32, i32) -> Color) {
    for y in 0..SIZE {
        for x in 0..SIZE {
            let c = pixel(x, y);
            image.set_pixel(x, y, c);
        }
    }
}

struct Painter {
    a: Color,
    b: Color,
    seed: i32,
    noise: Gd<FastNoiseLite>,
}

impl Painter {
    fn paint(&self, image: &mut Gd<Image>, pattern: &str, n: i32) {
        match pattern {
            "planks" => self.planks(image),
            "parquet" => self.parquet(image),
            "tiles" => self.tiles(image, n, 2),
            "checker" => self.checker(image),
            "grid" => self.tiles(image, 2, 1),
            "bricks" => self.bricks(image),
            "stones" => self.stones(image),
            "slabs" => self.tiles(image, 2, 2),
            "shingles" => self.shingles(image),
            "grain" => self.grain(image),
            "brushed" => self.brushed(image),
            "lockers" => self.lockers(image),
            "grass" => self.grass(image),
            "plaster" => self.speckle(image, 0.5),
            _ => self.speckle(image, 1.0),
        }
    }

    fn rng(&self) -> Gd<RandomNumberGenerator> {
        let mut rng = RandomNumberGenerator::new_gd();
        rng.set_seed(i64::from(self.seed) as u64);
        rng
    }

    /// Tiling noise: the same field sampled on a torus, so the edges meet.
    fn n(&self, x: i32, y: i32) -> f64 {
        let u = f64::from(x) / f64::from(SIZE) * TAU;
        let v = f64::from(y) / f64::from(SIZE) * TAU;
        f64::from(self.noise.get_noise_3d(
            (u.cos() * 8.0) as f32,
            (u.sin() * 8.0 + v.cos() * 8.0) as f32,
            (v.sin() * 8.0) as f32,
        ))
    }

    /// Noise darkens only where it is above nothing.
    fn worn(&self, c: Color, x: i32, y: i32, by: f64) -> Color {
        darkened(c, self.n(x, y).max(0.0) * by)
    }

    fn speckle(&self, image: &mut Gd<Image>, amount: f64) {
        let mut rng = self.rng();
        each(image, |x, y| {
            let grit = f64::from(rng.randf_range(-0.15, 0.15));
            let t = 0.5 + self.n(x, y) * 0.8 * amount + grit * amount;
            lerp(self.a, self.b, t.clamp(0.0, 1.0))
        });
    }

    fn planks(&self, image: &mut Gd<Image>) {
        const HEIGHT: i32 = SIZE / 8;
        let mut rng = self.rng();
        let rows: Vec<(i32, f64)> = (0..8)
            .map(|_| {
                let offset = rng.randi_range(0, SIZE - 1);
                (offset, f64::from(rng.randf_range(-0.25, 0.25)))
            })
            .collect();
        each(image, |x, y| {
            let (offset, shade) = rows[(y / HEIGHT) as usize];
            let along = (x + offset) % SIZE;
            let grain = (f64::from(along) * 0.18 + self.n(x, y) * 6.0).sin() * 0.18;
            let c = lerp(self.a, self.b, (0.45 + shade + grain).clamp(0.0, 1.0));
            if y % HEIGHT == 0 || along % (SIZE / 2) == 0 {
                darkened(c, 0.35)
            } else {
                c
            }
        });
    }

    fn parquet(&self, image: &mut Gd<Image>) {
        const CELL: i32 = SIZE / 4;
        const STRIP: i32 = CELL / 4;
        each(image, |x, y| {
            let flip = (x / CELL + y / CELL) % 2 == 0;
            let local = if flip { x % CELL } else { y % CELL };
            let strip = if (local / STRIP) % 2 == 0 { 0.25 } else { -0.1 };
            let t = 0.4 + strip + self.n(x, y) * 0.3;
            let c = lerp(self.a, self.b, t.clamp(0.0, 1.0));
            if x % CELL == 0 || y % CELL == 0 || local % STRIP == 0 {
                darkened(c, 0.3)
            } else {
                c
            }
        });
    }

    fn tiles(&self, image: &mut Gd<Image>, n: i32, grout: i32) {
        let cell = (SIZE / n).max(1);
        // Pixels past the last whole tile (a side that does not divide the picture) take the last tile's shade.
        let at = |p: i32| (p / cell).min(n - 1);
        let mut rng = self.rng();
        let shades: Vec<f64> = (0..n * n)
            .map(|_| f64::from(rng.randf_range(-0.04, 0.04)))
            .collect();
        each(image, |x, y| {
            if x % cell < grout || y % cell < grout {
                return self.b;
            }
            let shade = shades[(at(y) * n + at(x)) as usize];
            self.worn(shaded(self.a, shade), x, y, 0.06)
        });
    }

    fn checker(&self, image: &mut Gd<Image>) {
        const CELL: i32 = SIZE / 2;
        each(image, |x, y| {
            let c = if (x / CELL + y / CELL) % 2 == 0 {
                self.a
            } else {
                self.b
            };
            let c = self.worn(c, x, y, 0.05);
            if x % CELL == 0 || y % CELL == 0 {
                darkened(c, 0.2)
            } else {
                c
            }
        });
    }

    fn bricks(&self, image: &mut Gd<Image>) {
        const HEIGHT: i32 = SIZE / 8;
        const WIDTH: i32 = SIZE / 4;
        let mut rng = self.rng();
        let shades: Vec<f64> = (0..8 * 5)
            .map(|_| f64::from(rng.randf_range(-0.12, 0.12)))
            .collect();
        each(image, |x, y| {
            let row = y / HEIGHT;
            let shift = if row % 2 == 1 { WIDTH / 2 } else { 0 };
            let xs = (x + shift) % SIZE;
            if y % HEIGHT < 2 || xs % WIDTH < 2 {
                return self.b;
            }
            let shade = shades[(row * 5 + xs / WIDTH) as usize];
            self.worn(shaded(self.a, shade), x, y, 0.18)
        });
    }

    fn stones(&self, image: &mut Gd<Image>) {
        let cells = Cells::new(self.rng(), 14);
        each(image, |x, y| {
            let (best, second, shade) = cells.near(x, y);
            if second - best < 1.6 {
                return darkened(self.b, 0.3);
            }
            let t = 0.4 + self.n(x, y) * 0.5 + shade;
            lerp(self.a, self.b, t.clamp(0.0, 1.0))
        });
    }

    fn shingles(&self, image: &mut Gd<Image>) {
        const HEIGHT: i32 = SIZE / 8;
        each(image, |x, y| {
            let shift = if (y / HEIGHT) % 2 == 1 { SIZE / 16 } else { 0 };
            if (x + shift) % (SIZE / 8) == 0 {
                return darkened(self.b, 0.25);
            }
            let t = f64::from(y % HEIGHT) / f64::from(HEIGHT);
            lerp(self.a, self.b, t * 0.8 + self.n(x, y) * 0.2)
        });
    }

    fn grain(&self, image: &mut Gd<Image>) {
        each(image, |x, y| {
            let t = 0.5 + (f64::from(y) * 0.35 + self.n(x, y) * 8.0).sin() * 0.35;
            lerp(self.a, self.b, t.clamp(0.0, 1.0))
        });
    }

    fn brushed(&self, image: &mut Gd<Image>) {
        let mut rng = self.rng();
        let rows: Vec<f64> = (0..SIZE)
            .map(|_| f64::from(rng.randf_range(0.0, 1.0)))
            .collect();
        each(image, |x, y| {
            let t = rows[y as usize] * 0.7 + self.n(x, y) * 0.3;
            lerp(self.a, self.b, t.clamp(0.0, 1.0))
        });
    }

    fn lockers(&self, image: &mut Gd<Image>) {
        const DOOR: i32 = SIZE / 2;
        each(image, |x, y| {
            let lx = x % DOOR;
            if lx < 2 || y < 2 {
                self.b
            } else if y > 10 && y < 26 && lx > 12 && lx < DOOR - 12 && y % 4 < 2 {
                // Vents near the top, a handle half way down.
                lightened(self.b, 0.1)
            } else if lx > DOOR - 12 && lx < DOOR - 7 && y > 58 && y < 72 {
                Color::from_rgb(0.82, 0.82, 0.84)
            } else {
                self.worn(self.a, x, y, 0.1)
            }
        });
    }

    fn grass(&self, image: &mut Gd<Image>) {
        let mut rng = self.rng();
        each(image, |x, y| {
            let t = 0.5 + self.n(x, y) * 0.9;
            let c = lerp(self.a, self.b, t.clamp(0.0, 1.0));
            if f64::from(rng.randf()) < 0.12 {
                lightened(c, f64::from(rng.randf_range(0.05, 0.18)))
            } else {
                c
            }
        });
    }
}

/// A few points on a torus, for stones: how far a pixel is from the nearest edge between two cells, and a shade per cell.
struct Cells(Vec<(Vector2, f64)>);

impl Cells {
    fn new(mut rng: Gd<RandomNumberGenerator>, count: usize) -> Self {
        let size = f64::from(SIZE);
        Self(
            (0..count)
                .map(|_| {
                    let x = (f64::from(rng.randf()) * size) as f32;
                    let y = (f64::from(rng.randf()) * size) as f32;
                    (Vector2::new(x, y), f64::from(rng.randf_range(-0.2, 0.2)))
                })
                .collect(),
        )
    }

    /// The distances to the nearest and the second nearest point, and the nearest one's shade.
    fn near(&self, x: i32, y: i32) -> (f64, f64, f64) {
        let at = Vector2::new(x as f32, y as f32);
        let side = SIZE as f32;
        let mut found = (f64::INFINITY, f64::INFINITY, 0.0);
        for &(point, shade) in &self.0 {
            let mut d = f64::INFINITY;
            for ox in [-side, 0.0, side] {
                for oy in [-side, 0.0, side] {
                    d = d.min(f64::from(at.distance_to(point + Vector2::new(ox, oy))));
                }
            }
            if d < found.0 {
                found = (d, found.0, shade);
            } else if d < found.1 {
                found.1 = d;
            }
        }
        found
    }
}
