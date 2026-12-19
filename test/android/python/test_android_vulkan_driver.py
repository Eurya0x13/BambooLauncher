"""Driver selection for the launcher and the standalone SDL3 probe."""
import subprocess
import tempfile
import unittest
from pathlib import Path


CONFIG = Path(__file__).resolve().parents[3] / "scripts/android/sdl3/vulkan-driver.sh"


class VulkanDriverPackageTest(unittest.TestCase):
    def resolve(self, directory):
        return subprocess.run(
            ["bash", "-euc", '''
                source "$1"
                vulkan_driver_package "$2"
                echo "$driver_kind $driver_library $driver_id $driver_notice"
            ''', "test", str(CONFIG), str(directory)],
            text=True, capture_output=True,
        )

    def test_arm64_package_selects_one_driver(self):
        with tempfile.TemporaryDirectory() as temp:
            directory = Path(temp)
            for library, name in [("panfrost", "PANVK"), ("turnip", "TURNIP")]:
                with self.subTest(name=name):
                    hal = directory / f"libvulkan_{library}.so"
                    notice = directory / f"{name}-NOTICE"
                    hal.write_bytes(b"driver")
                    self.assertNotEqual(self.resolve(directory).returncode, 0)
                    notice.write_text("notice")
                    result = self.resolve(directory)
                    self.assertEqual(result.returncode, 0, result.stderr)
                    self.assertEqual(
                        result.stdout.strip(),
                        f"{name.lower()} {hal.name} VK_DRIVER_ID_MESA_{name} {notice.name}",
                    )
                    hal.unlink()
                    notice.unlink()

    def test_missing_empty_and_mixed_packages_are_rejected(self):
        with tempfile.TemporaryDirectory() as temp:
            directory = Path(temp)
            self.assertNotEqual(self.resolve(directory).returncode, 0)
            (directory / "PANVK-NOTICE").write_text("notice")
            (directory / "TURNIP-NOTICE").write_text("notice")
            (directory / "libvulkan_turnip.so").touch()
            self.assertNotEqual(self.resolve(directory).returncode, 0)

            for name in ["panfrost", "turnip"]:
                (directory / f"libvulkan_{name}.so").write_bytes(b"driver")

            self.assertNotEqual(self.resolve(directory).returncode, 0)

    def test_launcher_stages_distinct_loaders_and_one_shared_runtime(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            dest = root / "apk"
            shared = ("libadrenotools.so", "libmain_hook.so", "libhook_impl.so")

            for kind, library in [("turnip", "turnip"), ("panvk", "panfrost")]:
                src = root / kind
                src.mkdir()
                loader = f"libbamboo_vulkan_{kind}.so"
                notice = f"{kind.upper()}-NOTICE"
                hal = f"libvulkan_{library}.so"

                for name in (*shared, "ADRENOTOOLS-LICENSE", "LINKERNSBYPASS-LICENSE",
                             loader, hal, notice):
                    (src / name).write_text(name)

                command = ["bash", "-euc",
                           'source "$1"; stage_vulkan_driver "$2" "$3"',
                           "test", str(CONFIG), str(src), str(dest)]
                subprocess.run(command, check=True)
                self.assertEqual((dest / loader).read_text(), loader)
                self.assertEqual((dest / hal).read_text(), hal)
                self.assertEqual((dest / "vulkan-notices" / notice).read_text(), notice)

            self.assertEqual(len(list(dest.glob("*.so"))), len(shared) + 4)
            (src / shared[0]).write_text("incompatible")
            self.assertNotEqual(subprocess.run(command, capture_output=True).returncode, 0)
            self.assertEqual((dest / shared[0]).read_text(), shared[0])

    def test_unknown_driver_fails_before_checkout(self):
        with tempfile.TemporaryDirectory() as temp:
            builder = CONFIG.with_name("build-vulkan-probe-driver.sh")
            result = subprocess.run(
                ["bash", str(builder), temp, "unknown"],
                text=True, capture_output=True, timeout=5,
            )
            self.assertEqual(result.returncode, 2)
            self.assertIn("Unknown Vulkan driver", result.stderr)
            self.assertEqual(list(Path(temp).iterdir()), [])
