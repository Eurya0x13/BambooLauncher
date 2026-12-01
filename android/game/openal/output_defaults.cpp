#include <jni.h>
#include <oboe/Oboe.h>

extern "C" JNIEXPORT void JNICALL
Java_dev_bamboo_game_OpenALOutput_setDefaults(JNIEnv*, jclass, jint rate, jint burst)
{
    if (rate > 0) oboe::DefaultStreamValues::SampleRate = rate;
    if (burst > 0) oboe::DefaultStreamValues::FramesPerBurst = burst;
}
