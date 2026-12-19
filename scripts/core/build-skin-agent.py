"""Rebuild the embedded offline agent with JDK 17 and the pinned ASM tools."""
import os
import runpy
import sys
import tempfile
from pathlib import Path

tools = runpy.run_path(str(Path(__file__).with_name("build-minecraft-agent.py")))
root = tools["ROOT"]
java = tools["JAVA"]
cache = root / "target/skin-agent"
cache.mkdir(parents=True, exist_ok=True)
deps = Path(sys.argv[1]) if len(sys.argv) > 1 else cache
asm, tree, commons = [tools["dependency"](deps, key) for key in ("asm", "tree", "commons")]
jdk = tools["jdk"]
with tempfile.TemporaryDirectory(dir=cache) as temp:
    stage = Path(temp)
    classes = stage / "classes"
    out = stage / "out"
    cp = os.pathsep.join(map(str, (asm, tree, commons, stage)))

    jdk("javac", "--release", 8, "-cp", asm, "-d", classes, java / "dev/bamboo/skin/LocalSkin.java")
    tools["embed_asm"](classes, [asm])
    jdk("javac", "--release", 17, "-cp", cp, "-d", stage, java / "tools/RelocateAsm.java")
    jdk("java", "-cp", cp, "RelocateAsm", classes, out, "dev/bamboo/skin/asm/")
    jar = root / "core/assets/bamboo-skin.jar"
    tools["pack"](jar, out, out.rglob("*.class"),
                  "dev.bamboo.skin.LocalSkin", java / "third_party/asm/ASM-LICENSE")
    jar.chmod(0o644)
