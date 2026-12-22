// SPDX-License-Identifier: GPL-2.0-or-later
// Isolated libobs host. A synthetic source replaces all microphone hardware.
#include <obs.h>
#include <util/platform.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define ASSERT_OK(v) do { if (!(v)) { fprintf(stderr, "FAIL line %d: %s\n", __LINE__, #v); exit(1); } } while (0)
static void log_capture(int level, const char *fmt, va_list ap, void *ctx)
{
    (void)ctx;
    if (level <= LOG_WARNING) {
        vfprintf(stderr, fmt, ap);
        fputc('\n', stderr);
    }
}
static const char *title(void *data) { (void)data; return "Microphone fixture"; }
static void *create(obs_data_t *s, obs_source_t *source) { (void)s; return source; }
static void destroy(void *data) { (void)data; }
static struct obs_source_info sound = {
    .id = "rg_test_only", .type = OBS_SOURCE_TYPE_INPUT, .output_flags = OBS_SOURCE_AUDIO,
    .get_name = title, .create = create, .destroy = destroy
};

struct host {
    obs_source_t *mic, *fx;
    float left[1024], right[1024];
    struct obs_source_audio pcm;
    uint64_t samples;
    size_t callbacks;
    float peak;
};

static void observed(void *ctx, obs_source_t *src, const struct audio_data *audio, bool muted)
{
    struct host *h = ctx;
    ASSERT_OK(src == h->mic && !muted && audio->timestamp == h->pcm.timestamp);
    ASSERT_OK(audio->frames == h->pcm.frames && audio->data[0] && audio->data[1]);
    h->peak = 0.f;
    for (size_t i = 0; i < audio->frames; i++) {
        float sample = ((const float *)audio->data[0])[i];
        ASSERT_OK(isfinite(sample) && fabsf(sample) <= 1.f);
        ASSERT_OK(sample == ((const float *)audio->data[1])[i]);
        h->peak = fmaxf(h->peak, fabsf(sample));
    }
    h->callbacks++;
}

static float run(struct host *h, size_t n, int mode)
{
    ASSERT_OK(n && n <= 1024);
    for (size_t i = 0; i < n; i++) {
        double t = (double)(h->samples+i) * (6.28318530718 / 48000.);
        float x = .145*cos(t*155.) + .09*cos(t*310.) + .05*cos(t*465.);
        if (mode == 2) x = i % 2 ? NAN : INFINITY;
        h->left[i] = x;
        h->right[i] = mode == 1 ? -x : x;
    }
    size_t calls = h->callbacks;
    h->pcm.frames = (uint32_t)n;
    obs_source_output_audio(h->mic, &h->pcm);
    ASSERT_OK(h->callbacks == calls + 1);
    h->samples += n;
    h->pcm.timestamp += n * 1000000000ULL / h->pcm.samples_per_sec;
    return h->peak;
}

static void set_texture(struct host *h, bool value)
{
    obs_data_t *s = obs_data_create();
    obs_data_set_bool(s, "texture", value);
    obs_source_update(h->fx, s);
    obs_data_release(s);
}

int main(int argc, char **argv)
{
    ASSERT_OK(argc == 5);
    const uint32_t rate = (uint32_t)atoi(argv[3]);
    const bool failing = atoi(argv[4]) != 0;
    struct obs_audio_info cfg = { .samples_per_sec=rate, .speakers=SPEAKERS_STEREO };
    base_set_log_handler(log_capture, NULL);
    ASSERT_OK(obs_startup("ko-KR", NULL, NULL) && obs_reset_audio(&cfg));
    obs_module_t *module = NULL;
    ASSERT_OK(obs_open_module(&module, argv[1], argv[2]) == MODULE_SUCCESS);
    ASSERT_OK(obs_init_module(module));
    obs_register_source(&sound);
    struct host h = {
        .mic = obs_source_create("rg_test_only", "Mic", NULL, NULL),
        .fx = obs_source_create("replayguard_mask_v05", "Filter", NULL, NULL),
    };
    ASSERT_OK(h.mic && h.fx && obs_obj_get_data(h.fx));
    const char *name = obs_source_get_display_name("replayguard_mask_v05");
    ASSERT_OK(name && strstr(name, "Keyveil · 타건음 변환") && strstr(name, "0.6.17"));
    h.pcm = (struct obs_source_audio) {
        .data = {(const uint8_t *)h.left, (const uint8_t *)h.right},
        .format = AUDIO_FORMAT_FLOAT_PLANAR, .timestamp = os_gettime_ns(),
        .samples_per_sec=rate, .speakers=SPEAKERS_STEREO
    };
    obs_source_filter_add(h.mic, h.fx);
    obs_source_add_audio_capture_callback(h.mic, observed, &h);
    obs_data_t *d = obs_source_get_settings(h.fx);
    ASSERT_OK(obs_data_get_bool(d, "texture"));
    obs_data_release(d);
    obs_properties_t *props = obs_source_properties(h.fx);
    ASSERT_OK(props && obs_properties_get(props, "keyveil_mode") && obs_properties_get(props, "Warning"));
    obs_property_t *mode = obs_properties_get(props, "keyveil_mode");
    ASSERT_OK(obs_property_list_item_count(mode) == 2);
    ASSERT_OK(obs_property_list_item_int(mode, 0) == 1 && obs_property_list_item_int(mode, 1) == 0);
    ASSERT_OK(!strcmp(obs_property_list_item_name(mode, 0), "바꾸기"));
    ASSERT_OK(!strcmp(obs_property_list_item_name(mode, 1), "줄이기"));
    ASSERT_OK(obs_properties_get(props, rate == 48000 ? "Description" : "Format"));
    obs_property_t *personal = obs_properties_get(props, "PersonalModel");
    obs_property_t *fallback = obs_properties_get(props, "DefaultModel");
    ASSERT_OK((personal != NULL) != (fallback != NULL));
    ASSERT_OK(!failing || personal);  // The fault fixture simulates loading a profile.
    const char *expect = getenv("KEYVEIL_EXPECT_PERSONAL");
    if (!failing && expect) {
        ASSERT_OK(!strcmp(expect, "0") || !strcmp(expect, "1"));
        ASSERT_OK((personal != NULL) == (expect[0] == '1'));
    }
    const char *model = obs_property_description(personal ? personal : fallback);
    ASSERT_OK(model && strstr(model, personal ? "개인 모델을 사용" : "기본 모델을 사용"));
    ASSERT_OK(strstr(model, "OBS를 다시 시작"));
    obs_properties_destroy(props);
    if (rate != 48000 || failing) {
        for (int i = 0; i < 12; i++)
            ASSERT_OK(run(&h, 1024, 0) == 0.f);
        if (failing) {
            props = obs_source_properties(h.fx);
            ASSERT_OK(obs_properties_get(props, "Fault"));
            obs_properties_destroy(props);
        }
    } else {
        set_texture(&h, false);
        d = obs_source_get_settings(h.fx);
        ASSERT_OK(obs_data_get_int(d, "keyveil_mode") == 0);
        obs_data_release(d);
        ASSERT_OK(run(&h, 480, 0) == 0.f && run(&h, 480, 0) == 0.f);
        ASSERT_OK(run(&h, 480, 0) == 0.f);
        ASSERT_OK(run(&h, 200, 0) > 1.e-7f);
        obs_source_set_enabled(h.fx, false);
        obs_source_set_enabled(h.fx, true);
        ASSERT_OK(run(&h, 127, 0) == 0.f);
        for (int i = 0; i < 8; i++) run(&h, 1024, 0);
        ASSERT_OK(h.peak > 1.e-7f);
        h.pcm.timestamp += 400000000;
        ASSERT_OK(run(&h, 256, 0) == 0.f);
        for (int i = 0; i < 8; i++) run(&h, 482, 0);
        ASSERT_OK(h.peak > 1.e-7f);
        obs_source_filter_remove(h.mic, h.fx);
        obs_source_filter_add(h.mic, h.fx);
        for (int i = 0; i < 9; i++) ASSERT_OK(run(&h, 521, 1) == 0.f);
        for (int i = 0; i < 9; i++) ASSERT_OK(run(&h, 709, 2) == 0.f);
        set_texture(&h, true);
        for (int i = 0; i < 100; i++) run(&h, 1024, 0);
        ASSERT_OK(h.peak > 1.e-7f);
    }
    obs_source_remove_audio_capture_callback(h.mic, observed, &h);
    obs_source_filter_remove(h.mic, h.fx);
    obs_source_release(h.fx);
    obs_source_release(h.mic);
    obs_wait_for_destroy_queue();
    obs_shutdown();
    fprintf(stderr, "PASS rate=%u injected_fault=%d callbacks=%zu\n", rate, failing, h.callbacks);
    return 0;
}
