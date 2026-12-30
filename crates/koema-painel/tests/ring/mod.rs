//! Whether the keyboard shows as a ring around what has it, read from two pictures: one with the
//! keyboard there and one without. The Loja, which has the Painel's look, reads its own with it.

/// How far around a control its ring is looked for.
/// An option inside a gear's block is up to 16 pixels further in than its place says.
pub const AROUND: i32 = 24;

pub type Place = (i32, i32, i32, i32);

/// What is drawn at `place` and [`AROUND`] it.
pub fn cut(rgba: &[u8], width: usize, (x, y, w, h): Place) -> Vec<[u8; 3]> {
    let height = (rgba.len() / 4 / width) as i32;
    (y - AROUND..y + h + AROUND)
        .flat_map(|y| (x - AROUND..x + w + AROUND).map(move |x| (x, y)))
        .map(|(x, y)| {
            (
                x.clamp(0, width as i32 - 1) as usize,
                y.clamp(0, height - 1) as usize,
            )
        })
        .map(|at| pixel_of(rgba, width, at))
        .collect()
}

/// Whether what the keyboard changes at a control is a ring: on each side a line of 1 to 4 pixels
/// that tells at 3 to 1 or more from what was there, and nothing changed right inside it, as a text
/// that is selected would be. `sides` of the four are enough.
pub fn a_ring(with: &[[u8; 3]], without: &[[u8; 3]], width: usize, sides: usize) -> Result<(), String> {
    let told = |x: usize, y: usize| {
        (with.get(y * width + x).zip(without.get(y * width + x)))
            .is_some_and(|(a, b)| contrast(*a, *b) >= 3.0)
    };
    let points: Vec<_> = (0..with.len())
        .map(|at| (at % width, at / width))
        .filter(|(x, y)| told(*x, *y))
        .collect();
    let ends =
        |of: fn(&(usize, usize)) -> usize| Some((points.iter().map(of).min()?, points.iter().map(of).max()?));
    let (Some((left, right)), Some((top, bottom))) = (ends(|at| at.0), ends(|at| at.1)) else {
        return Err("nothing changes at 3 to 1".into());
    };
    // the outline is a little inside where the control is round
    let line = |at: &dyn Fn(usize) -> bool| {
        let Some(start) = (0..4).find(|depth| at(*depth)) else {
            return false;
        };
        let thick = (start..start + 5).take_while(|depth| at(*depth)).count();
        thick <= 4 && !at(start + thick) && !at(start + thick + 1)
    };
    // over the middle half of the side
    let share = |from: usize, to: usize, side: &dyn Fn(usize, usize) -> bool| {
        let long = to - from + 1;
        let middle = from + long / 4..=to - long / 4;
        let all = middle.clone().count();
        middle.filter(|along| line(&|depth| side(*along, depth))).count() * 100 / all
    };
    let shares = [
        share(left, right, &|x, depth| told(x, top + depth)),
        share(left, right, &|x, depth| {
            bottom >= depth && told(x, bottom - depth)
        }),
        share(top, bottom, &|y, depth| told(left + depth, y)),
        share(top, bottom, &|y, depth| right >= depth && told(right - depth, y)),
    ];
    match shares.iter().filter(|share| **share >= 70).count() >= sides {
        true => Ok(()),
        false => Err(format!(
            "{} points, and of each side {shares:?} in 100",
            points.len()
        )),
    }
}

/// Whether nothing drawn around `a` is drawn around `b`.
#[allow(dead_code)] // the Loja's test reads one control at a time
pub fn apart(a: Place, b: Place) -> bool {
    let far = 2 * AROUND;
    a.0 + a.2 + far < b.0 || b.0 + b.2 + far < a.0 || a.1 + a.3 + far < b.1 || b.1 + b.3 + far < a.1
}

/// The WCAG contrast of two colours.
pub fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let light = |c: [u8; 3]| {
        let channel = |v: u8| {
            let v = f64::from(v) / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(c[0]) + 0.7152 * channel(c[1]) + 0.0722 * channel(c[2])
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The colour of the pixel `(x, y)` of a picture of the monitor, `width` px wide.
pub fn pixel_of(rgba: &[u8], width: usize, (x, y): (usize, usize)) -> [u8; 3] {
    let at = (y * width + x) * 4;
    [rgba[at], rgba[at + 1], rgba[at + 2]]
}
