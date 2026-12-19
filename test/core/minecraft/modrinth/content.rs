use super::*;

#[test]
fn routes_resource_packs_and_both_shader_formats_to_the_game_directories() {
    assert_eq!(
        ContentKind::ResourcePack.directory(&[]),
        PackDirectory::ResourcePacks
    );
    assert_eq!(
        ContentKind::Shader.directory(&["iris".into(), "optifine".into()]),
        PackDirectory::ShaderPacks
    );

    for loader in ["canvas", "vanilla"] {
        assert_eq!(
            ContentKind::Shader.directory(&[loader.into()]),
            PackDirectory::ResourcePacks
        );
    }
}
