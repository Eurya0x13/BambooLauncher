#include "oboe_playback.h"
#include <cassert>

using namespace std::chrono_literals;

int main()
{
    oboe::AudioStreamBuilder builder;
    oboe::AudioStream stream;
    oboe::ManagedStream device{&stream};

    using oboe::Result;
    using oboe::SharingMode;
    assert(bamboo::audio::openPlayback(builder, device) == Result::OK);
    assert(builder.attempts == std::vector{SharingMode::Exclusive});
    builder.exclusive = Result::ErrorUnavailable;
    builder.attempts.clear();
    assert(bamboo::audio::openPlayback(builder, device) == Result::OK);
    assert((builder.attempts == std::vector{SharingMode::Exclusive, SharingMode::Shared}));
    builder.shared = Result::ErrorUnavailable;
    builder.attempts.clear();
    builder.apiAttempts.clear();
    using oboe::AudioApi;
    assert(bamboo::audio::openPlayback(builder, device) == Result::OK);
    assert((builder.apiAttempts == std::vector{AudioApi::Unspecified, AudioApi::Unspecified,
        AudioApi::OpenSLES}));
    assert((builder.attempts == std::vector{SharingMode::Exclusive, SharingMode::Shared,
        SharingMode::Shared}));
    assert(builder.getAudioApi() == AudioApi::Unspecified);
    builder.opensl = Result::ErrorUnavailable;
    assert(bamboo::audio::openPlayback(builder, device) == Result::ErrorUnavailable);
    builder.aaudioAvailable = false;
    builder.apiAttempts.clear();
    assert(bamboo::audio::openPlayback(builder, device) == Result::ErrorUnavailable);
    assert((builder.apiAttempts == std::vector{AudioApi::Unspecified, AudioApi::Unspecified}));

    bamboo::audio::PlaybackTuner monitor{stream};
    assert(monitor.frames() == 384);
    for (int size : {576, 768}) {
        stream.frames = size;
        monitor.start();
        monitor.start();
        auto deadline = std::chrono::steady_clock::now() + 5s;
        while (monitor.frames() != size && std::chrono::steady_clock::now() < deadline)
            std::this_thread::sleep_for(10ms);

        assert(monitor.frames() == size);
        monitor.stop();
        auto stopped = stream.tuneCalls.load();
        std::this_thread::sleep_for(300ms);
        assert(stream.tuneCalls.load() == stopped);
    }
    monitor.start(); // Destruction also joins the worker.
}
