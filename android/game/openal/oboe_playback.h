#pragma once

#include <atomic>
#include <chrono>
#include <condition_variable>
#include <mutex>
#include <thread>

#include <oboe/Oboe.h>

namespace bamboo::audio {

inline oboe::Result openPlayback(oboe::AudioStreamBuilder& builder, oboe::ManagedStream& stream)
{
    builder.setSharingMode(oboe::SharingMode::Exclusive);
    auto result = builder.openManagedStream(stream);
    // Android can grant a shared stream directly. Retry only when open failed.
    if (result != oboe::Result::OK) {
        builder.setSharingMode(oboe::SharingMode::Shared);
        result = builder.openManagedStream(stream);
    }
    if (result != oboe::Result::OK && builder.willUseAAudio()) {
        // Keep the caller's API choice for subsequent format negotiation.
        const auto requested = builder.getAudioApi();
        builder.setAudioApi(oboe::AudioApi::OpenSLES);
        result = builder.openManagedStream(stream);
        builder.setAudioApi(requested);
    }
    return result;
}

// Oboe's AAudio XRun query and buffer accessors take the stream lock. Keep
// the tuner on the control side. The audio callback only renders samples.
class PlaybackTuner {
public:
    explicit PlaybackTuner(oboe::AudioStream& stream)
        : mStream(stream), mTuner(stream), mFrames(stream.getBufferSizeInFrames()) {}

    ~PlaybackTuner() { stop(); }

    void start()
    {
        if (mThread.joinable()) return;
        mStopping = false;
        mThread = std::thread([this] {
            std::unique_lock<std::mutex> lock{mMutex};
            int steady_ticks = 0;
            int32_t last_frames = mFrames.load(std::memory_order_relaxed);
            while (!mWake.wait_for(lock, std::chrono::milliseconds{250},
                                   [this] { return mStopping; })) {
                if (mTuner.tune() != oboe::Result::OK) break;
                const auto frames = mStream.getBufferSizeInFrames();
                if (frames > 0) {
                    mFrames.store(frames, std::memory_order_relaxed);
                    if (frames == last_frames) {
                        // Stop polling once the stream stays stable for 5 seconds without XRuns.
                        if (++steady_ticks >= 20) break;
                    } else {
                        last_frames = frames;
                        steady_ticks = 0;
                    }
                }
                if (mTuner.isAtMaximumBufferSize()) break;
            }
        });
    }

    void stop()
    {
        if (!mThread.joinable()) return;
        {
            std::lock_guard<std::mutex> lock{mMutex};
            mStopping = true;
        }
        mWake.notify_one();
        mThread.join();
    }

    int32_t frames() const { return mFrames.load(std::memory_order_relaxed); }

private:
    oboe::AudioStream& mStream;
    oboe::LatencyTuner mTuner;
    std::atomic<int32_t> mFrames;
    std::mutex mMutex;
    std::condition_variable mWake;
    bool mStopping{};
    std::thread mThread;
};

} // namespace bamboo::audio
