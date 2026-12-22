//! The behaviour-cloning net's forward pass: `GSBotMlp.forward`, the same arithmetic in the same precision
//! (weights and rows are f32, each sum is f64), so a policy answers the same bits either way.

/// What a layer does to each sum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Linear,
    Tanh,
    Relu,
}

impl Act {
    /// The script's own numbers: 0 linear, 1 tanh, 2 relu.
    pub fn from_code(code: i32) -> Option<Self> {
        match code {
            0 => Some(Self::Linear),
            1 => Some(Self::Tanh),
            2 => Some(Self::Relu),
            _ => None,
        }
    }
}

#[derive(Debug)]
struct Layer {
    inputs: usize,
    act: Act,
    /// `[out][in]`, row-major.
    weights: Vec<f32>,
    biases: Vec<f32>,
}

/// A net and its two work rows; [`Mlp::forward`] allocates nothing.
#[derive(Default, Debug)]
pub struct Mlp {
    scales: Vec<f32>,
    layers: Vec<Layer>,
    row: Vec<f32>,
    next: Vec<f32>,
}

impl Mlp {
    /// A net from its widths (input first), one activation a layer, one scale an input, and per layer
    /// the weights then the biases. `None` when the parts do not fit each other.
    pub fn new(sizes: &[i32], acts: &[i32], scales: &[f32], weights: &[f32]) -> Option<Self> {
        let sizes: Vec<usize> = sizes
            .iter()
            .map(|&n| usize::try_from(n).ok().filter(|&n| n > 0))
            .collect::<Option<_>>()?;
        if sizes.len() < 2 || acts.len() != sizes.len() - 1 || scales.len() != sizes[0] {
            return None;
        }
        let mut rest = weights;
        let mut layers = Vec::with_capacity(acts.len());
        for (pair, &code) in sizes.windows(2).zip(acts) {
            let (inputs, outputs) = (pair[0], pair[1]);
            let count = inputs.checked_mul(outputs)?;
            let (own, after) = rest.split_at_checked(count)?;
            let (biases, after) = after.split_at_checked(outputs)?;
            layers.push(Layer {
                inputs,
                act: Act::from_code(code)?,
                weights: own.to_vec(),
                biases: biases.to_vec(),
            });
            rest = after;
        }
        if !rest.is_empty() {
            return None;
        }
        let widest = sizes.iter().copied().max()?;
        Some(Self {
            scales: scales.to_vec(),
            layers,
            row: Vec::with_capacity(widest),
            next: Vec::with_capacity(widest),
        })
    }

    /// The net's answer to a raw observation; `None` for one of the wrong size.
    pub fn forward(&mut self, obs: &[f32]) -> Option<&[f32]> {
        if self.layers.is_empty() || obs.len() != self.scales.len() {
            return None;
        }
        self.row.clear();
        self.row.extend(
            obs.iter()
                .zip(&self.scales)
                .map(|(&x, &scale)| (f64::from(x) / f64::from(scale)) as f32),
        );
        for layer in &self.layers {
            self.next.clear();
            for (weights, &bias) in layer.weights.chunks(layer.inputs).zip(&layer.biases) {
                let mut sum = f64::from(bias);
                for (&w, &x) in weights.iter().zip(&self.row) {
                    sum += f64::from(w) * f64::from(x);
                }
                let out = match layer.act {
                    Act::Linear => sum,
                    Act::Tanh => sum.tanh(),
                    Act::Relu if sum < 0.0 => 0.0,
                    Act::Relu => sum,
                };
                self.next.push(out as f32);
            }
            std::mem::swap(&mut self.row, &mut self.next);
        }
        Some(&self.row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_layers_by_hand() {
        // Scaled input (2, 3); hidden relu: 2 - 3 + 0.5 = -0.5 -> 0, and 2 + 3 + 1 = 6; out 0 * 4 + 6 * 0.5 - 1 = 2.
        let weights = [1.0, -1.0, 1.0, 1.0, 0.5, 1.0, 4.0, 0.5, -1.0];
        let mut net = Mlp::new(&[2, 2, 1], &[2, 0], &[0.5, 1.0], &weights).expect("a net");
        assert_eq!(net.forward(&[1.0, 3.0]), Some(&[2.0_f32][..]));
        assert_eq!(
            net.forward(&[1.0, 3.0]),
            Some(&[2.0_f32][..]),
            "the same again"
        );
    }

    #[test]
    fn tanh_is_taken_in_f64() {
        let mut net = Mlp::new(&[1, 1], &[1], &[1.0], &[0.3, 0.1]).expect("a net");
        let sum = f64::from(0.1_f32) + f64::from(0.3_f32) * f64::from(0.7_f32);
        assert_eq!(net.forward(&[0.7]), Some(&[sum.tanh() as f32][..]));
    }

    #[test]
    fn parts_that_do_not_fit_are_refused() {
        assert!(
            Mlp::new(&[1, 1], &[0], &[1.0], &[1.0]).is_none(),
            "a bias short"
        );
        assert!(
            Mlp::new(&[1, 1], &[0], &[1.0], &[1.0, 0.0, 0.0]).is_none(),
            "one over"
        );
        assert!(
            Mlp::new(&[1, 1], &[3], &[1.0], &[1.0, 0.0]).is_none(),
            "no such activation"
        );
        assert!(Mlp::new(&[1, 0], &[0], &[1.0], &[]).is_none(), "no width");
        let mut net = Mlp::new(&[1, 1], &[0], &[1.0], &[1.0, 0.0]).expect("a net");
        assert!(net.forward(&[1.0, 2.0]).is_none(), "a wrong observation");
    }
}
