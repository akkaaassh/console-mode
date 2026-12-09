// JNI bridge between UxPlay's AirPlay core (lib/raop) and the Kotlin app.
// Licensed GPL-3.0 (it links UxPlay's GPL-3.0 code).

#include <jni.h>
#include <pthread.h>
#include <string.h>
#include <stdlib.h>
#include <stdarg.h>
#include <stdio.h>
#include <math.h>
#include <mutex>
#include <string>
#include <vector>

#ifdef __ANDROID__
#include <android/log.h>
#define ALOG(prio, ...) __android_log_print(prio, "AirPlayTV", __VA_ARGS__)
#define PRIO_ERR ANDROID_LOG_ERROR
#define PRIO_INFO ANDROID_LOG_INFO
#define PRIO_DEBUG ANDROID_LOG_DEBUG
#else
#define ALOG(prio, ...) do { fprintf(stderr, __VA_ARGS__); fputc('\n', stderr); } while (0)
#define PRIO_ERR 0
#define PRIO_INFO 1
#define PRIO_DEBUG 2
#endif

extern "C" {
#include "raop.h"
#include "dnssd.h"
#include "logger.h"
#include "stream.h"
}

#include "ALACDecoder.h"
#include "ALACBitUtilities.h"

// ---------------------------------------------------------------------------
// JVM plumbing
// ---------------------------------------------------------------------------

static JavaVM *g_vm = nullptr;
static jclass g_bridge = nullptr;   // com.akash.airplaytv.AirPlayBridge
static pthread_key_t g_detach_key;

static jmethodID m_registerService, m_unregisterService, m_videoSize, m_videoData,
        m_audioFormat, m_audioData, m_audioPcm, m_volume, m_connections, m_connReset,
        m_videoReset, m_feedback, m_client, m_audioFlush, m_videoFlush, m_log;

static void detach_thread(void *) {
    if (g_vm) g_vm->DetachCurrentThread();
}

static JNIEnv *get_env() {
    JNIEnv *env = nullptr;
    if (!g_vm) return nullptr;
    if (g_vm->GetEnv((void **) &env, JNI_VERSION_1_6) == JNI_OK) return env;
#ifdef __ANDROID__
    if (g_vm->AttachCurrentThread(&env, nullptr) != JNI_OK) return nullptr;
#else
    if (g_vm->AttachCurrentThread((void **) &env, nullptr) != JNI_OK) return nullptr;
#endif
    pthread_setspecific(g_detach_key, env);   // detach automatically when the thread exits
    return env;
}

static void clear_exception(JNIEnv *env) {
    if (env->ExceptionCheck()) {
        env->ExceptionDescribe();
        env->ExceptionClear();
    }
}

extern "C" JNIEXPORT jint JNI_OnLoad(JavaVM *vm, void *) {
    g_vm = vm;
    pthread_key_create(&g_detach_key, detach_thread);
    JNIEnv *env = nullptr;
    if (vm->GetEnv((void **) &env, JNI_VERSION_1_6) != JNI_OK) return JNI_ERR;
    jclass local = env->FindClass("com/akash/airplaytv/AirPlayBridge");
    if (!local) return JNI_ERR;
    g_bridge = (jclass) env->NewGlobalRef(local);
    env->DeleteLocalRef(local);

    m_registerService = env->GetStaticMethodID(g_bridge, "onRegisterService",
            "(Ljava/lang/String;Ljava/lang/String;I[Ljava/lang/String;[Ljava/lang/String;)I");
    m_unregisterService = env->GetStaticMethodID(g_bridge, "onUnregisterService", "(Ljava/lang/String;)V");
    m_videoSize = env->GetStaticMethodID(g_bridge, "onVideoSize", "(III)V");
    m_videoData = env->GetStaticMethodID(g_bridge, "onVideoData", "([BI)V");
    m_audioFormat = env->GetStaticMethodID(g_bridge, "onAudioFormat", "(I)V");
    m_audioData = env->GetStaticMethodID(g_bridge, "onAudioData", "([BI)V");
    m_audioPcm = env->GetStaticMethodID(g_bridge, "onAudioPcm", "([BI)V");
    m_volume = env->GetStaticMethodID(g_bridge, "onVolume", "(F)V");
    m_connections = env->GetStaticMethodID(g_bridge, "onConnections", "(I)V");
    m_connReset = env->GetStaticMethodID(g_bridge, "onConnReset", "(I)V");
    m_videoReset = env->GetStaticMethodID(g_bridge, "onVideoReset", "(I)V");
    m_feedback = env->GetStaticMethodID(g_bridge, "onFeedback", "()V");
    m_client = env->GetStaticMethodID(g_bridge, "onClient", "(Ljava/lang/String;Ljava/lang/String;)V");
    m_audioFlush = env->GetStaticMethodID(g_bridge, "onAudioFlush", "()V");
    m_videoFlush = env->GetStaticMethodID(g_bridge, "onVideoFlush", "()V");
    m_log = env->GetStaticMethodID(g_bridge, "onLog", "(ILjava/lang/String;)V");
    if (env->ExceptionCheck()) {
        clear_exception(env);
        return JNI_ERR;
    }
    return JNI_VERSION_1_6;
}

static jstring new_jstring(JNIEnv *env, const char *s) {
    // NewStringUTF needs "modified UTF-8"; device names are plain UTF-8, which is
    // fine except for 4-byte sequences (emoji). Replace those with '?'.
    std::string clean;
    if (s) {
        for (const unsigned char *p = (const unsigned char *) s; *p; ) {
            if (*p >= 0xF0) {
                clean += '?';
                p++;
                while ((*p & 0xC0) == 0x80) p++;
            } else {
                clean += (char) *p++;
            }
        }
    }
    return env->NewStringUTF(clean.c_str());
}

static void call_void(jmethodID m, ...) {
    JNIEnv *env = get_env();
    if (!env || !m) return;
    va_list args;
    va_start(args, m);
    env->CallStaticVoidMethodV(g_bridge, m, args);
    va_end(args);
    clear_exception(env);
}

static void send_bytes(jmethodID m, const unsigned char *data, int len, int extra) {
    JNIEnv *env = get_env();
    if (!env || !m || !data || len <= 0) return;
    jbyteArray arr = env->NewByteArray(len);
    if (!arr) { clear_exception(env); return; }
    env->SetByteArrayRegion(arr, 0, len, (const jbyte *) data);
    env->CallStaticVoidMethod(g_bridge, m, arr, (jint) extra);
    clear_exception(env);
    env->DeleteLocalRef(arr);
}

// ---------------------------------------------------------------------------
// dnssd hooks used by dnssd_android.c
// ---------------------------------------------------------------------------

extern "C" int android_dnssd_register(const char *type, const char *name, unsigned short port,
                                      int count, const char **keys, const char **values) {
    JNIEnv *env = get_env();
    if (!env) return -1;
    jclass strClass = env->FindClass("java/lang/String");
    jobjectArray jkeys = env->NewObjectArray(count, strClass, nullptr);
    jobjectArray jvalues = env->NewObjectArray(count, strClass, nullptr);
    for (int i = 0; i < count; i++) {
        jstring k = new_jstring(env, keys[i]);
        jstring v = new_jstring(env, values[i]);
        env->SetObjectArrayElement(jkeys, i, k);
        env->SetObjectArrayElement(jvalues, i, v);
        env->DeleteLocalRef(k);
        env->DeleteLocalRef(v);
    }
    jstring jtype = new_jstring(env, type);
    jstring jname = new_jstring(env, name);
    jint ret = env->CallStaticIntMethod(g_bridge, m_registerService, jtype, jname, (jint) port, jkeys, jvalues);
    if (env->ExceptionCheck()) { clear_exception(env); ret = -1; }
    env->DeleteLocalRef(jtype);
    env->DeleteLocalRef(jname);
    env->DeleteLocalRef(jkeys);
    env->DeleteLocalRef(jvalues);
    env->DeleteLocalRef(strClass);
    return ret;
}

extern "C" void android_dnssd_unregister(const char *type) {
    JNIEnv *env = get_env();
    if (!env) return;
    jstring jtype = new_jstring(env, type);
    env->CallStaticVoidMethod(g_bridge, m_unregisterService, jtype);
    clear_exception(env);
    env->DeleteLocalRef(jtype);
}

// ---------------------------------------------------------------------------
// ALAC (used by AirPlay audio-only streaming, e.g. Music app)
// ---------------------------------------------------------------------------

static std::mutex g_alac_lock;
static ALACDecoder *g_alac = nullptr;
static std::vector<uint8_t> g_pcm;

static void alac_init() {
    // Magic cookie for 44100 Hz / 16 bit / stereo, 352 frames per packet (same as UxPlay)
    static const uint8_t cookie[] = {
        0x00, 0x00, 0x00, 0x24, 'a', 'l', 'a', 'c', 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x01, 0x60, 0x00, 0x10, 0x28, 0x0a, 0x0e, 0x02, 0x00, 0xff,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xac, 0x44
    };
    std::lock_guard<std::mutex> lock(g_alac_lock);
    if (g_alac) return;
    g_alac = new ALACDecoder();
    if (g_alac->Init((void *) cookie, sizeof(cookie)) != 0) {
        ALOG(PRIO_ERR, "ALAC decoder init failed");
        delete g_alac;
        g_alac = nullptr;
    }
    g_pcm.resize(4096 * 2 * 2);
}

static void alac_decode_and_send(unsigned char *data, int len) {
    uint32_t frames = 0;
    {
        std::lock_guard<std::mutex> lock(g_alac_lock);
        if (!g_alac) return;
        BitBuffer bits;
        BitBufferInit(&bits, data, (uint32_t) len);
        if (g_alac->Decode(&bits, g_pcm.data(), 352, 2, &frames) != 0 || frames == 0) return;
    }
    send_bytes(m_audioPcm, g_pcm.data(), (int) (frames * 4), 44100);
}

// ---------------------------------------------------------------------------
// raop callbacks
// ---------------------------------------------------------------------------

static raop_t *g_raop = nullptr;
static dnssd_t *g_dnssd = nullptr;
static std::mutex g_server_lock;
static int g_open_connections = 0;
static double g_client_volume = 0.0;
static unsigned char g_audio_ct = 0;

static void cb_conn_init(void *) {
    call_void(m_connections, (jint) ++g_open_connections);
}

static void cb_conn_destroy(void *) {
    if (g_open_connections > 0) g_open_connections--;
    call_void(m_connections, (jint) g_open_connections);
}

static void cb_conn_reset(void *, int reason) { call_void(m_connReset, (jint) reason); }
static void cb_conn_feedback(void *) { call_void(m_feedback); }

static void cb_video_reset(void *, reset_type_t type) { call_void(m_videoReset, (jint) type); }

static int cb_video_set_codec_and_size(void *, video_codec_t codec, unsigned short, unsigned short,
                                       unsigned short, unsigned short, unsigned short width, unsigned short height) {
    call_void(m_videoSize, (jint) codec, (jint) width, (jint) height);
    return 0;
}

static void cb_video_process(void *, raop_ntp_t *, video_decode_struct *data) {
    // data is H.264 (or H.265) Annex-B: every NAL begins with 00 00 00 01.
    // A first byte that is not 0 means decryption failed: drop it.
    if (!data || data->data_len <= 4 || data->data[0] != 0) return;
    send_bytes(m_videoData, data->data, data->data_len, data->is_h265 ? 1 : 0);
}

static void cb_audio_get_format(void *, unsigned char *ct, unsigned short *spf, bool *, bool *, uint64_t *) {
    g_audio_ct = *ct;
    ALOG(PRIO_INFO, "audio format ct=%d spf=%d", (int) *ct, (int) *spf);
    if (*ct == 2) alac_init();
    call_void(m_audioFormat, (jint) *ct);
}

static void cb_audio_process(void *, raop_ntp_t *, audio_decode_struct *data) {
    if (!data || data->data_len <= 0) return;
    switch (data->ct) {
    case 2:   // ALAC
        alac_decode_and_send(data->data, data->data_len);
        break;
    case 4:   // AAC-LC
    case 8:   // AAC-ELD (screen mirroring)
        send_bytes(m_audioData, data->data, data->data_len, (int) data->ct);
        break;
    case 1:   // uncompressed 16-bit stereo PCM (rare; treated as little-endian like UxPlay)
        send_bytes(m_audioPcm, data->data, data->data_len, 44100);
        break;
    default:
        break;
    }
}

static void cb_audio_flush(void *) { call_void(m_audioFlush); }
static void cb_video_flush(void *) { call_void(m_videoFlush); }
static void cb_video_pause(void *) {}
static void cb_video_resume(void *) {}

static double cb_audio_set_client_volume(void *) { return g_client_volume; }

static void cb_audio_set_volume(void *, float volume) {
    // AirPlay volume is in dB, -30..0, with -144 meaning mute.
    float gain;
    if (volume <= -144.0f) {
        gain = 0.0f;
    } else {
        if (volume < -30.0f) volume = -30.0f;
        if (volume > 0.0f) volume = 0.0f;
        float frac = (30.0f + volume) / 30.0f;          // slider position 0..1
        // perceptual taper: halve loudness for every halving of the slider
        gain = (frac <= 0.0f) ? 0.0f : powf(10.0f, (10.0f * log10f(frac) / log10f(2.0f)) / 20.0f);
        if (gain > 1.0f) gain = 1.0f;
    }
    g_client_volume = volume;
    call_void(m_volume, (jfloat) gain);
}

static void cb_audio_set_metadata(void *, const void *, int) {}
static void cb_audio_set_coverart(void *, const void *, int) {}
static void cb_audio_stop_coverart(void *) {}
static void cb_audio_set_progress(void *, uint32_t *, uint32_t *, uint32_t *) {}
static void cb_mirror_video_running(void *, bool) {}

static void cb_report_client_request(void *, char *deviceid, char *model, char *name, bool *admit) {
    *admit = true;
    JNIEnv *env = get_env();
    if (!env) return;
    jstring jname = new_jstring(env, name ? name : "iPhone");
    jstring jmodel = new_jstring(env, model ? model : "");
    env->CallStaticVoidMethod(g_bridge, m_client, jname, jmodel);
    clear_exception(env);
    env->DeleteLocalRef(jname);
    env->DeleteLocalRef(jmodel);
    (void) deviceid;
}

static void cb_log(void *, int level, const char *msg) {
    int prio = (level <= LOGGER_ERR) ? PRIO_ERR : (level <= LOGGER_INFO ? PRIO_INFO : PRIO_DEBUG);
    ALOG(prio, "%s", msg);
    if (level <= LOGGER_INFO) {
        JNIEnv *env = get_env();
        if (!env) return;
        jstring jmsg = new_jstring(env, msg);
        env->CallStaticVoidMethod(g_bridge, m_log, (jint) level, jmsg);
        clear_exception(env);
        env->DeleteLocalRef(jmsg);
    }
}

// ---------------------------------------------------------------------------
// native methods
// ---------------------------------------------------------------------------

static void stop_locked() {
    if (g_raop) {
        raop_destroy(g_raop);
        g_raop = nullptr;
    }
    if (g_dnssd) {
        dnssd_unregister_raop(g_dnssd);
        dnssd_unregister_airplay(g_dnssd);
        dnssd_destroy(g_dnssd);
        g_dnssd = nullptr;
    }
    g_open_connections = 0;
    std::lock_guard<std::mutex> lock(g_alac_lock);
    delete g_alac;
    g_alac = nullptr;
}

extern "C" JNIEXPORT jint JNICALL
Java_com_akash_airplaytv_AirPlayBridge_nativeStart(JNIEnv *env, jclass, jstring jname, jstring jmac,
                                                   jbyteArray jhw, jint width, jint height, jint fps,
                                                   jstring jkeyfile) {
    std::lock_guard<std::mutex> lock(g_server_lock);
    stop_locked();

    static bool ntp_ready = false;
    if (!ntp_ready) {
        ntp_global_init();
        ntp_ready = true;
    }

    const char *name = env->GetStringUTFChars(jname, nullptr);
    const char *mac = env->GetStringUTFChars(jmac, nullptr);
    const char *keyfile = env->GetStringUTFChars(jkeyfile, nullptr);
    std::string sname(name), smac(mac), skey(keyfile);
    env->ReleaseStringUTFChars(jname, name);
    env->ReleaseStringUTFChars(jmac, mac);
    env->ReleaseStringUTFChars(jkeyfile, keyfile);

    jsize hwlen = env->GetArrayLength(jhw);
    std::vector<char> hw(hwlen);
    env->GetByteArrayRegion(jhw, 0, hwlen, (jbyte *) hw.data());

    raop_callbacks_t cbs;
    memset(&cbs, 0, sizeof(cbs));
    cbs.conn_init = cb_conn_init;
    cbs.conn_destroy = cb_conn_destroy;
    cbs.conn_reset = cb_conn_reset;
    cbs.conn_feedback = cb_conn_feedback;
    cbs.audio_process = cb_audio_process;
    cbs.video_process = cb_video_process;
    cbs.audio_flush = cb_audio_flush;
    cbs.video_flush = cb_video_flush;
    cbs.video_pause = cb_video_pause;
    cbs.video_resume = cb_video_resume;
    cbs.audio_set_client_volume = cb_audio_set_client_volume;
    cbs.audio_set_volume = cb_audio_set_volume;
    cbs.audio_get_format = cb_audio_get_format;
    cbs.audio_set_metadata = cb_audio_set_metadata;
    cbs.audio_set_coverart = cb_audio_set_coverart;
    cbs.audio_stop_coverart_rendering = cb_audio_stop_coverart;
    cbs.audio_set_progress = cb_audio_set_progress;
    cbs.report_client_request = cb_report_client_request;
    cbs.video_reset = cb_video_reset;
    cbs.video_set_codec_and_size = cb_video_set_codec_and_size;
    cbs.mirror_video_running = cb_mirror_video_running;

    g_raop = raop_init(&cbs);
    if (!g_raop) {
        ALOG(PRIO_ERR, "raop_init failed");
        return -1;
    }
    raop_set_log_callback(g_raop, cb_log, nullptr);
    raop_set_log_level(g_raop, LOGGER_INFO);

    // nohold = 1: a new phone can take over from the one currently mirroring
    if (raop_init2(g_raop, 1, smac.c_str(), skey.c_str())) {
        ALOG(PRIO_ERR, "raop_init2 failed");
        raop_destroy(g_raop);
        g_raop = nullptr;
        return -2;
    }

    if (width > 0) raop_set_plist(g_raop, "width", width);
    if (height > 0) raop_set_plist(g_raop, "height", height);
    if (fps > 0) {
        raop_set_plist(g_raop, "refreshRate", fps);
        raop_set_plist(g_raop, "maxFPS", fps);
    }

    unsigned short tcp[3] = {0, 0, 0};
    unsigned short udp[3] = {0, 0, 0};
    raop_set_tcp_ports(g_raop, tcp);
    raop_set_udp_ports(g_raop, udp);

    unsigned short port = raop_get_port(g_raop);
    if (raop_start_httpd(g_raop, &port) < 0) {
        ALOG(PRIO_ERR, "could not start AirPlay HTTP server");
        raop_destroy(g_raop);
        g_raop = nullptr;
        return -3;
    }
    raop_set_port(g_raop, port);

    int err = 0;
    g_dnssd = dnssd_init(sname.c_str(), (int) strlen(sname.c_str()), hw.data(), (int) hw.size(), 0, &err);
    if (!g_dnssd || err) {
        ALOG(PRIO_ERR, "dnssd_init failed: %d", err);
        stop_locked();
        return -4;
    }
    raop_set_dnssd(g_raop, g_dnssd);   // also hands the public key to dnssd

    if (dnssd_register_raop(g_dnssd, port) != 0 || dnssd_register_airplay(g_dnssd, port) != 0) {
        ALOG(PRIO_ERR, "service advertising failed");
        stop_locked();
        return -5;
    }
    ALOG(PRIO_INFO, "AirPlay receiver \"%s\" running on port %d", sname.c_str(), (int) port);
    return (jint) port;
}

extern "C" JNIEXPORT void JNICALL
Java_com_akash_airplaytv_AirPlayBridge_nativeStop(JNIEnv *, jclass) {
    std::lock_guard<std::mutex> lock(g_server_lock);
    stop_locked();
}

// After a lost connection UxPlay restarts its HTTP server so the next phone can connect cleanly.
extern "C" JNIEXPORT void JNICALL
Java_com_akash_airplaytv_AirPlayBridge_nativeResetConnections(JNIEnv *, jclass) {
    std::lock_guard<std::mutex> lock(g_server_lock);
    if (!g_raop) return;
    raop_stop_httpd(g_raop);
    raop_remove_known_connections(g_raop);
    g_open_connections = 0;
    unsigned short port = raop_get_port(g_raop);
    raop_start_httpd(g_raop, &port);
    raop_set_port(g_raop, port);
}
