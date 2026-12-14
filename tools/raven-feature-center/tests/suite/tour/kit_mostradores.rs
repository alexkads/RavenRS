//! The steps of the page in src/widgets/kit/mostradores.rs.

use super::*;

/// The number a screen reader hears from the dial or the bar with this name.
fn reading(c: &mut Center, name: &str) -> f64 {
    c.settle();
    let tree = c.ui.access_tree();
    let found =
        tree.nodes.iter().find(|n| n.role == Role::ProgressIndicator && n.name.as_deref() == Some(name));
    let node = found.unwrap_or_else(|| panic!("no dial {name}: {:?}", c.texts()));
    node.numeric.unwrap_or_else(|| panic!("{name} says no number")).value
}

#[test]
fn the_dials_and_the_lights_follow_the_pedals_up_to_the_red_line() {
    let mut c = Center::memory("ana");
    c.press("Velocímetro e luzes");
    assert!(c.says("120 km/h · máxima 120 km/h · abaixo da faixa vermelha"), "{:?}", c.texts());
    for dial in ["Velocidade", "Velocidade na pista", "Velocidade em arco", "Velocidade digital"] {
        assert!((reading(&mut c, dial) - 120.0).abs() < 0.1, "{dial}");
    }
    assert!((reading(&mut c, "Temperatura do motor") - 95.0).abs() < 0.1, "a scale of its own");
    assert!(c.says("95,0"), "format writes the comma: {:?}", c.texts());
    let lit = reading(&mut c, "Luzes de troca");

    c.press("Acelerar");
    c.press("Acelerar");
    assert!(c.says("200 km/h · máxima 200 km/h · na faixa vermelha"), "{:?}", c.texts());
    assert!((reading(&mut c, "Velocidade") - 200.0).abs() < 0.1);
    assert!(reading(&mut c, "Luzes de troca") > lit, "the lights go up with it");
    assert!(reading(&mut c, "Nível do som") > 0.0 && reading(&mut c, "Carga, ao contrário") > 0.0);

    c.press("Acelerar");
    let limit = c.description_of("Luzes de troca");
    assert!(limit.is_some(), "at the limit the lights say so");
    c.press("Frear");
    c.press("Frear");
    assert!(c.says("160 km/h · máxima 240 km/h"), "the highest stays: {:?}", c.texts());
    assert!(c.description_of("Luzes de troca").is_none(), "and the alarm is over");
}

impl Center {
    /// What a screen reader hears after the name of this dial or bar.
    fn description_of(&mut self, name: &str) -> Option<String> {
        self.settle();
        let tree = self.ui.access_tree();
        tree.nodes
            .iter()
            .find(|n| n.role == Role::ProgressIndicator && n.name.as_deref() == Some(name))
            .and_then(|n| n.description.clone())
    }
}
