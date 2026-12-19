import hashlib
import subprocess
import unittest
from unittest.mock import patch

from android_frame_capture import Device
from android_pacing_compare import audit_submissions, compare, device_identity_evidence


def one_swap():
    return {
        "egl_swap_calls": 1, "egl_swaps_in_swappy": 1, "window_monotonic_ns": [10, 100],
        "frame_timeline": {"frames": [{
            "surface_generation": 1, "surface_binding": 1, "submission_sequence": 3,
            "swap_succeeded": True, "swap_return_monotonic_ns": 54,
            "queue_buffer_completions": 1, "queue_buffer_complete_monotonic_ns": 50,
            "host_attempt_id": 20,
        }]},
        "host_frame_timeline": {
            "attempts": [{"id": 20, "result": "ok", "game_frame_id": 7, "end_monotonic_ns": 55,
                          "native_attempts": [{"submission_sequence": 3}]}],
            "game_frames": [{"id": 7, "host_attempt_ids": [20],
                             "events": [{"phase": "fps_limit", "monotonic_ns": 60, "value": 260}]}],
            "scopes": [{"event": "poll"}],
        },
    }


def sample_run(start):
    temps = {"cpu_c": 40, "gpu_cached_c": 35, "battery_c": 26}
    limits = {"cpu_c": 2, "gpu_cached_c": 2, "battery_c": .4}

    return {"context": {"serial": "usb-test", "device": {"model": "test phone"}},
            "backend": "swappy",
            "actual_window_monotonic_ns": [start,start+1], "metrics": {"display_fps": 60},
            "native_sha256": {"libMobileGL.so": "a"},
            "thermal": {"mean_c": temps, "limits": limits}}


class PacingCompareTest(unittest.TestCase):
    def test_same_frame_handoff_checks_both_owners(self):
        for backend in ("system-egl", "swappy"):
            with self.subTest(backend=backend):
                sample = one_swap()
                paced = int(backend == "swappy")
                sample["egl_swaps_in_swappy"] = paced
                host = sample["host_frame_timeline"]
                host["attempts"][0]["start_monotonic_ns"] = 30
                events = host["game_frames"][0]["events"]
                events[0]["value"] = 120

                events.extend([{"phase": "pacing_cap", "monotonic_ns": 25, "value": 120},
                               {"phase": "pacing_receipt", "monotonic_ns": 56, "value": paced}])
                self.assertEqual(
                    audit_submissions(sample, backend, 120, "same_frame")["swappy_submissions"],
                    paced)

                for event, field, invalid in ((1, "value", 90), (1, "monotonic_ns", 31),
                                               (2, "value", 1 - paced), (2, "monotonic_ns", 54)):
                    with self.subTest(event=event, field=field):
                        old = events[event][field]
                        events[event][field] = invalid
                        with self.assertRaises(ValueError):
                            audit_submissions(sample, backend, 120, "same_frame")
                        events[event][field] = old

                with self.assertRaisesRegex(ValueError, "legacy"):
                    audit_submissions(sample, backend, 120)

                events.pop()

                with self.assertRaisesRegex(ValueError, "handoff receipt"):
                    audit_submissions(sample, backend, 120, "same_frame")

    def test_swappy_rejects_second_limiter_and_unobserved_game_cap(self):
        sample = one_swap()
        sample["host_frame_timeline"]["scopes"].append({"event": "wait"})

        with self.assertRaisesRegex(ValueError, "timed GLFW wait"):
            audit_submissions(sample, "swappy", 260)

        sample = one_swap()
        sample["host_frame_timeline"]["game_frames"][0]["events"] = []

        with self.assertRaisesRegex(ValueError, "post-swap"):
            audit_submissions(sample, "swappy", 260)

    def test_every_native_submission_needs_one_enqueue(self):
        for count in (0, 2):
            with self.subTest(count=count):
                sample = one_swap()
                sample["frame_timeline"]["frames"][0]["queue_buffer_completions"] = count
                with self.assertRaisesRegex(ValueError, "queue completion"):
                    audit_submissions(sample, "swappy", 260)

    def test_host_return_outside_right_edge_still_requires_cap_and_native_success(self):
        sample = one_swap()
        sample["host_frame_timeline"]["attempts"][0]["result"] = None

        with self.assertRaisesRegex(ValueError, "inside the observation window"):
            audit_submissions(sample, "swappy", 260)

        sample["window_monotonic_ns"][1] = 52
        audit = audit_submissions(sample, "swappy", 260)
        self.assertEqual(audit["host_return_marker_beyond_right_edge"], 1)

    def test_pair_rejects_different_workloads_and_reused_window(self):
        run = {"context": {"scenario": "grassland"}, "backend": "swappy",
               "actual_window_monotonic_ns": [1,2]}

        with self.assertRaisesRegex(ValueError, "scenario differs"):
            compare(run, {**run, "context": {"scenario": "menu"}})

        with self.assertRaisesRegex(ValueError, "same capture"):
            compare(run, run)

    def test_slow_result_is_reported_and_explicit_temperature_limit_is_enforced(self):
        run, test = sample_run(1), sample_run(3)
        test["metrics"]["display_fps"] = 45
        test["thermal"]["mean_c"]["cpu_c"] = 45
        result = compare(run, test)

        self.assertEqual(result["candidate_minus_reference"]["display_fps"], -15)
        self.assertEqual(result["temperature_differences_larger_than_within_run_drift_limits"],
                         ["cpu_c"])

        with self.assertRaisesRegex(ValueError, "cpu_c pair difference"):
            compare(run, test, (2,2,.4))

    def test_same_frame_owner_comparison_requires_same_apk(self):
        reference, candidate = sample_run(1), sample_run(3)
        reference["backend"] = "system-egl"

        for run in (reference, candidate):
            run["context"]["limiter_protocol"] = "same_frame"
            run["apk_sha256"] = {"base.apk": "same"}

        compare(reference, candidate)
        candidate["apk_sha256"]["base.apk"] = "other"
        with self.assertRaisesRegex(ValueError, "same QA APK"):
            compare(reference, candidate)

    def test_capture_hashes_an_available_hardware_serial_only(self):
        device = Device("transport")
        for value, code, expected in ((
            "test-phone\r\n", 0, hashlib.sha256(b"test-phone").hexdigest()),
                                      ("UNKNOWN", 0, None), ("", 0, None),
                                      ("getprop failed", 1, None)):
            with self.subTest(value=value), patch.object(
                device, "run", return_value=subprocess.CompletedProcess(
                    [], code, stdout=value)) as run:
                self.assertEqual(device.serial_digest(), expected)
                run.assert_called_once_with(
                    "shell", "-T", "getprop", "ro.serialno", timeout=5, check=False)

        with patch.object(device, "run", side_effect=subprocess.TimeoutExpired("getprop", 5)):
            self.assertIsNone(device.serial_digest())

    def test_identity_survives_reconnection_and_rejects_endpoint_reuse(self):
        ref, test = sample_run(1), sample_run(3)
        ref["context"]["serial"], test["context"]["serial"] = "192.0.2.1:1001", "192.0.2.1:1002"
        ref["ro_serialno_sha256"] = test["ro_serialno_sha256"] = "a"*64

        self.assertEqual(compare(ref, test)["device_identity_evidence"], "ro.serialno SHA-256")
        test["context"]["serial"] = ref["context"]["serial"]
        test["ro_serialno_sha256"] = "b"*64

        with self.assertRaisesRegex(ValueError, "stable device identities differ"):
            compare(ref, test)

    def test_mixed_capture_uses_available_identity_evidence(self):
        legacy, new = sample_run(1), sample_run(3)
        new["ro_serialno_sha256"] = hashlib.sha256(b"usb-test").hexdigest()
        new["context"]["serial"] = "192.0.2.1:2000"

        self.assertEqual(device_identity_evidence(new, legacy),
                         "legacy ADB serial matches ro.serialno SHA-256")
        legacy["context"]["serial"] = "192.0.2.1:1000"
        with self.assertRaisesRegex(ValueError, "cannot match legacy device"):
            device_identity_evidence(legacy, new)

        legacy["context"]["serial"] = new["context"]["serial"]
        self.assertEqual(device_identity_evidence(legacy, new),
                         "legacy ADB endpoint and recorded device metadata")

    def test_renderer_change_requires_its_literal_name(self):
        ref, test = sample_run(1), sample_run(3)
        test["native_sha256"]["libMobileGL.so"] = "b"

        with self.assertRaisesRegex(ValueError, "unexpected native payload"):
            compare(ref, test)

        self.assertEqual(compare(
            ref, test, allowed_native_changes=["libMobileGL.so"])["changed_native_libraries"],
                         ["libMobileGL.so"])

        with self.assertRaisesRegex(ValueError, "literal native library"):
            compare(ref, test, allowed_native_changes=["lib*.so"])


if __name__ == "__main__":
    unittest.main()
