#pragma once

#include <atomic>
#include <cstdint>
#include <vector>

// Host doubles for the Android stream boundary. The NDK build uses Google's headers.
namespace oboe {
enum class SharingMode { Shared, Exclusive };
enum class AudioApi { Unspecified, OpenSLES };
enum class Result { OK, ErrorUnavailable };
struct AudioStream {
    std::atomic<int32_t> frames{384}, tuneCalls{0};
    int32_t getBufferSizeInFrames() const { return frames.load(); }
};
using ManagedStream = AudioStream*;

struct AudioStreamBuilder {
    SharingMode requested{};
    std::vector<SharingMode> attempts;
    std::vector<AudioApi> apiAttempts;
    AudioApi api = AudioApi::Unspecified;
    bool aaudioAvailable = true;
    Result exclusive = Result::OK, shared = Result::OK, opensl = Result::OK;
    bool willUseAAudio() const { return aaudioAvailable && api != AudioApi::OpenSLES; }
    AudioApi getAudioApi() const { return api; }
    void setAudioApi(AudioApi value) {
        api = value;
    }
    void setSharingMode(SharingMode mode) {
        requested = mode;
    }
    Result openManagedStream(ManagedStream&) {
        attempts.push_back(requested);
        apiAttempts.push_back(api);
        if (!willUseAAudio()) return opensl;
        return requested == SharingMode::Exclusive ? exclusive : shared;
    }
};

struct LatencyTuner {
    AudioStream& stream;
    explicit LatencyTuner(AudioStream& s) : stream(s) {}
    Result tune() {
        ++stream.tuneCalls;
        return Result::OK;
    }
    bool isAtMaximumBufferSize() const { return false; }
};
}
