#include <jni.h>
#include <dlfcn.h>
#include <cstdint>
#include <string>
#include <mutex>
#include <vector>

struct Api {
    void *lib = nullptr;
    char *(*generate)() = nullptr;
    char *(*open)(const char *, const char *, const char *) = nullptr;
    char *(*call)(uint64_t, const char *) = nullptr;
    void (*close)(uint64_t) = nullptr;
    uint8_t *(*take)(uint64_t, const char *, uint32_t, size_t *) = nullptr;
    void (*free_string)(char *) = nullptr;
    void (*free_bytes)(uint8_t *, size_t) = nullptr;
    bool valid() const { return generate && open && call && close && take && free_string && free_bytes; }
};
static Api &api() {
    static Api a;
    static std::once_flag once;
    std::call_once(once, [&] {
        a.lib = dlopen("librelay_mobile_core.so", RTLD_NOW | RTLD_LOCAL);
        if (!a.lib) return;
        a.generate = reinterpret_cast<decltype(a.generate)>(dlsym(a.lib, "relay_mobile_generate_identity"));
        a.open = reinterpret_cast<decltype(a.open)>(dlsym(a.lib, "relay_mobile_open"));
        a.call = reinterpret_cast<decltype(a.call)>(dlsym(a.lib, "relay_mobile_call"));
        a.close = reinterpret_cast<decltype(a.close)>(dlsym(a.lib, "relay_mobile_close"));
        a.take = reinterpret_cast<decltype(a.take)>(dlsym(a.lib, "relay_mobile_take"));
        a.free_string = reinterpret_cast<decltype(a.free_string)>(dlsym(a.lib, "relay_mobile_free_string"));
        a.free_bytes = reinterpret_cast<decltype(a.free_bytes)>(dlsym(a.lib, "relay_mobile_free_bytes"));
    });
    return a;
}
static bool ready(JNIEnv *env) {
    if (api().valid()) return true;
    env->ThrowNew(env->FindClass("java/lang/IllegalStateException"), "Relay native library could not be loaded");
    return false;
}
static std::string bytes(JNIEnv *env, jbyteArray array) {
    if (!array) return {};
    jsize n = env->GetArrayLength(array);
    std::string result(static_cast<size_t>(n), '\0');
    if (n) env->GetByteArrayRegion(array, 0, n, reinterpret_cast<jbyte *>(result.data()));
    return result;
}
static jbyteArray string_result(JNIEnv *env, char *result) {
    if (!result) return nullptr;
    std::string value(result);
    api().free_string(result);
    auto out = env->NewByteArray(static_cast<jsize>(value.size()));
    if (out && !value.empty()) env->SetByteArrayRegion(out, 0, static_cast<jsize>(value.size()), reinterpret_cast<const jbyte *>(value.data()));
    return out;
}
extern "C" JNIEXPORT jbyteArray JNICALL Java_dev_relay_mobile_NativeBridge_generate(JNIEnv *env, jclass) {
    return ready(env) ? string_result(env, api().generate()) : nullptr;
}
extern "C" JNIEXPORT jbyteArray JNICALL Java_dev_relay_mobile_NativeBridge_open(JNIEnv *env, jclass, jbyteArray key, jbyteArray cert, jbyteArray dir) {
    if (!ready(env)) return nullptr;
    auto k = bytes(env,key), c = bytes(env,cert), d = bytes(env,dir);
    return string_result(env, api().open(k.c_str(),c.c_str(),d.c_str()));
}
extern "C" JNIEXPORT jbyteArray JNICALL Java_dev_relay_mobile_NativeBridge_call(JNIEnv *env, jclass, jlong handle, jbyteArray command) {
    if (!ready(env)) return nullptr;
    auto c = bytes(env,command);
    return string_result(env, api().call(static_cast<uint64_t>(handle),c.c_str()));
}
extern "C" JNIEXPORT jbyteArray JNICALL Java_dev_relay_mobile_NativeBridge_take(JNIEnv *env, jclass, jlong handle, jstring session, jint kind) {
    if (!ready(env) || !session) return nullptr;
    const char *id = env->GetStringUTFChars(session,nullptr);
    if (!id) return nullptr;
    size_t n = 0;
    uint8_t *p = api().take(static_cast<uint64_t>(handle),id,static_cast<uint32_t>(kind),&n);
    env->ReleaseStringUTFChars(session,id);
    if (!p) return nullptr;
    auto out = env->NewByteArray(static_cast<jsize>(n));
    if (out) env->SetByteArrayRegion(out,0,static_cast<jsize>(n),reinterpret_cast<jbyte *>(p));
    api().free_bytes(p,n);
    return out;
}
extern "C" JNIEXPORT void JNICALL Java_dev_relay_mobile_NativeBridge_close(JNIEnv *env, jclass, jlong handle) {
    if (ready(env)) api().close(static_cast<uint64_t>(handle));
}