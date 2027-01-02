# GameActivity and its Android dependencies, shared by launcher and probe DEX builds.
# The Java agent and the guest JVM overlays are packaged separately.
game_java_dir="$android_dir/java/dev/bamboo/game"
game_java_inputs=(
    "$game_java_dir/GameActivity.java"
    "$game_java_dir/GameSessionService.java"
    "$game_java_dir/GameGyroscope.java"
    "$game_java_dir/GyroLook.java"
    "$game_java_dir/GamePerformanceManager.java"
    "$game_java_dir/CapturePermission.java"
    "$game_java_dir/OpenALOutput.java"
    "$game_java_dir/StartupPanel.java"
    "$game_java_dir/GameTextInput.java"
    "$game_java_dir/GameInputControls.java"
    "$game_java_dir/GameEditConnection.java"
    "$game_java_dir/ExternalInput.java"
    "$game_java_dir/GameInputKeys.java"
    "$game_java_dir/ControlProfile.java"
    "$game_java_dir/ControlOverlayView.java"
    "$game_java_dir/Motion.java"
    "$game_java_dir/GamePanel.java"
    "$game_java_dir/PanelKeyboard.java"
    "$game_java_dir/FrameRateHud.java"
)
