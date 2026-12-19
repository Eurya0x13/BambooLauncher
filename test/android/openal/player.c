#include <AL/al.h>
#include <AL/alc.h>
#include <AL/alext.h>
#include <jni.h>
#include <stdint.h>
#include <string.h>
#include <time.h>

// The two Activities run in separate processes. Each worker owns one OpenAL context.
enum { BED_VOICES = 24 };
static ALCdevice *device;
static ALCcontext *context;
static ALuint pulse, bed[BED_VOICES], buffers[2];

JNIEXPORT jstring JNICALL Java_dev_bamboo_audioqa_ProbeActivity_openPlayer(
        JNIEnv *env, jclass cls, jshortArray pcm, jshortArray background) {
    (void)cls;
    device = alcOpenDevice(NULL);
    if (!device) return NULL;

    context = alcCreateContext(device, NULL);
    if (!context || !alcMakeContextCurrent(context)) return NULL;

    alGenBuffers(2, buffers);
    jshortArray inputs[] = {pcm, background};
    for (int i = 0; i < 2; i++) {
        jsize n = (*env)->GetArrayLength(env, inputs[i]);
        jshort *samples = (*env)->GetShortArrayElements(env, inputs[i], NULL);
        if (!samples) return NULL;

        alBufferData(buffers[i], AL_FORMAT_MONO16, samples, n * (int)sizeof(*samples), 48000);
        (*env)->ReleaseShortArrayElements(env, inputs[i], samples, JNI_ABORT);
    }

    alGenSources(1, &pulse);
    alSourcei(pulse, AL_BUFFER, buffers[0]);
    alGenSources(BED_VOICES, bed);

    for (int i = 0; i < BED_VOICES; i++) {
        alSourcei(bed[i], AL_BUFFER, buffers[1]);
        alSourcei(bed[i], AL_LOOPING, AL_TRUE);
        alSourcef(bed[i], AL_GAIN, 0.005f);
        alSourcef(bed[i], AL_PITCH, 0.75f + 0.025f * i);
    }

    alSourcePlayv(BED_VOICES, bed);
    if (alGetError() != AL_NO_ERROR) return NULL;

    const char *name = alcGetString(device, ALC_ALL_DEVICES_SPECIFIER);

    return name ? (*env)->NewStringUTF(env, name) : NULL;
}

JNIEXPORT jlong JNICALL Java_dev_bamboo_audioqa_ProbeActivity_play(JNIEnv *env, jclass cls) {
    (void)env;
    (void)cls;
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    alSourcePlay(pulse);

    return alGetError() == AL_NO_ERROR ? (int64_t)ts.tv_sec * 1000000000 + ts.tv_nsec : 0;
}

JNIEXPORT void JNICALL Java_dev_bamboo_audioqa_ProbeActivity_closePlayer(JNIEnv *env, jclass cls) {
    (void)env;
    (void)cls;

    if (context) {
        if (pulse) alDeleteSources(1, &pulse);
        if (bed[0]) alDeleteSources(BED_VOICES, bed);
        if (buffers[0]) alDeleteBuffers(2, buffers);

        alcMakeContextCurrent(NULL);
        alcDestroyContext(context);
    }

    if (device) alcCloseDevice(device);

    context = NULL;
    device = NULL;
    pulse = 0;
    memset(bed, 0, sizeof(bed));
    memset(buffers, 0, sizeof(buffers));
}
