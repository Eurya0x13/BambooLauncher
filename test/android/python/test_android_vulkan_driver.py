"""Driver selection for the launcher and the standalone SDL3 probe."""
import subprocess
import tempfile
import unittest
from pathlib import Path
from zipfile import ZipFile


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

    def unpack(self, archive, kind):
        return subprocess.run(
            ["bash", "-euc", '''
                source "$1"
                unpack_vulkan_driver "$2" "$3" "$4"
                vulkan_driver_package "$4"
                echo "$driver_kind $archive_name $driver_library $driver_url $driver_sha256"
            ''', "test", str(CONFIG), kind, str(archive), str(archive.parent)],
            text=True, capture_output=True,
        )

    def test_turnip_keeps_apk_name_and_uses_local_notice(self):
        with tempfile.TemporaryDirectory() as temp:
            directory = Path(temp)
            archive = directory / "driver.zip"
            with ZipFile(archive, "w") as package:
                package.writestr("libvulkan_freedreno.so", b"turnip")
                package.writestr("NOTICE.txt", "unexpected upstream notice")

            result = self.unpack(archive, "turnip")
            self.assertEqual(result.returncode, 0, result.stderr)
            kind, filename, library, url, digest = result.stdout.split()
            self.assertEqual(kind, "turnip")
            self.assertEqual(library, "libvulkan_turnip.so")
            self.assertTrue(filename.endswith(".zip"))
            self.assertTrue(url.endswith("/" + filename))
            self.assertEqual((directory / library).read_bytes(), b"turnip")
            self.assertFalse((directory / "libvulkan_freedreno.so").exists())
            notice = (directory / "TURNIP-NOTICE").read_text()
            self.assertIn("Turnip and Freedreno contributors", notice)
            self.assertNotIn("unexpected upstream notice", notice)
            self.assertIn(url, notice)
            self.assertIn(digest, notice)

    def test_panvk_keeps_its_archive_notice(self):
        with tempfile.TemporaryDirectory() as temp:
            directory = Path(temp)
            archive = directory / "driver.zip"
            with ZipFile(archive, "w") as package:
                package.writestr("libvulkan_panfrost.so", b"panvk")
                package.writestr("NOTICE.txt", "upstream notice")

            result = self.unpack(archive, "panvk")
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual((directory / "libvulkan_panfrost.so").read_bytes(), b"panvk")
            self.assertTrue((directory / "PANVK-NOTICE").read_text().startswith("upstream notice"))

    def test_missing_or_empty_turnip_payload_fails(self):
        for name in ["libvulkan_turnip.so", "libvulkan_freedreno.so"]:
            with self.subTest(name=name), tempfile.TemporaryDirectory() as temp:
                archive = Path(temp) / "driver.zip"
                with ZipFile(archive, "w") as package:
                    package.writestr(name, b"" if name == "libvulkan_freedreno.so" else b"wrong")
                self.assertNotEqual(self.unpack(archive, "turnip").returncode, 0)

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
