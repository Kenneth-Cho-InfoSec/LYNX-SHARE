use lynx_core::song::mixer::EffectKind;
use lynx_pluginmodel::pluginlayout as pl;

#[test]
fn generated_layouts_cover_kinds_without_fl_arrangement() {
    assert!(!pl::has_fl_layout(EffectKind::Distortion));
    assert!(!pl::layout_for(EffectKind::Distortion).items.is_empty());
    assert!(pl::has_fl_layout(EffectKind::FruityPhaser));

    pl::show_generated_layouts_only(true);
    let generated = pl::layout_for(EffectKind::FruityPhaser);
    pl::show_generated_layouts_only(false);

    assert!(generated.fl.is_empty());
    assert!(!generated.items.is_empty());
    assert_eq!(pl::layout_for(EffectKind::FruityPhaser).fl, "Fruity Phaser");
}
