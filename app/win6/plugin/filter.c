// SPDX-License-Identifier: GPL-2.0-or-later
#include <obs-module.h>
#include <stdatomic.h>
#include <string.h>
#include <math.h>

OBS_DECLARE_MODULE()
OBS_MODULE_USE_DEFAULT_LOCALE("replayguard-mask", "en-US")
MODULE_EXPORT const char *obs_module_description(void)
{
    return "Keyveil 0.6.17 preview | 48 kHz microphone filter with randomized keyboard texture";
}
extern void *rgmask_create(bool *personal);
extern void rgmask_destroy(void *);
extern bool rgmask_process(void *, float *, size_t, bool, bool, size_t);

// These flags mirror the internal status bridge in src/live.rs.
enum { ATTACHED = 1, ENABLED = 2, MUTED = 4, FAULT = 8, TEXTURE = 16 };
extern void *rg_live_create(bool personal, uint32_t rate);
extern void rg_live_flag(void *handle, uint32_t flag, bool value);
extern void rg_live_packet(void *handle, uint32_t rate, float peak, bool fault);
extern void rg_live_destroy(void *handle);

typedef struct {
    void *processor;
    bool personal;  // immutable after creation, even while OBS edits settings
    signal_handler_t *signals, *parent_signals;
    obs_source_t *source;
    void *live;
    atomic_bool texture, reset, fault;
    uint64_t next_time;  // audio thread only
} mask_filter;

static const char *title(void *unused)
{
    UNUSED_PARAMETER(unused);
    return obs_module_text("Name");
}

static bool supported(audio_t *audio)
{
    return audio && audio_output_get_sample_rate(audio) == 48000 &&
           audio_output_get_channels(audio) >= 1 &&
           audio_output_get_channels(audio) <= MAX_AV_PLANES;
}

static void defaults(obs_data_t *s)
{
    obs_data_set_default_bool(s, "texture", true);
    obs_data_set_default_int(s, "keyveil_mode", 1);
}

static void update(void *data, obs_data_t *s)
{
    mask_filter *f = data;
    // Existing scenes store a bool. Preserve it until the user picks a mode.
    const bool replace = obs_data_has_user_value(s, "keyveil_mode")
        ? obs_data_get_int(s, "keyveil_mode") == 1 : obs_data_get_bool(s, "texture");
    obs_data_set_default_int(s, "keyveil_mode", replace ? 1 : 0);
    atomic_store(&f->texture, replace);
    rg_live_flag(f->live, TEXTURE, replace);
}

static void mark_reset(void *data, calldata_t *event)
{
    UNUSED_PARAMETER(event);
    mask_filter *f = data;
    atomic_store(&f->reset, true);
    rg_live_flag(f->live, ENABLED, obs_source_enabled(f->source));
}

static void on_mute(void *data, calldata_t *event)
{
    mask_filter *f = data;
    rg_live_flag(f->live, MUTED, calldata_bool(event, "muted"));
}

static void detached(void *data, obs_source_t *source)
{
    UNUSED_PARAMETER(source);
    mask_filter *f = data;
    if (f->parent_signals)
        signal_handler_disconnect(f->parent_signals, "mute", on_mute, f);
    f->parent_signals = NULL;
    rg_live_flag(f->live, ATTACHED, false);
    atomic_store(&f->reset, true);
}

static void attached(void *data, obs_source_t *source)
{
    mask_filter *f = data;
    mark_reset(data, NULL);
    f->parent_signals = obs_source_get_signal_handler(source);
    if (f->parent_signals)
        signal_handler_connect(f->parent_signals, "mute", on_mute, f);
    rg_live_flag(f->live, MUTED, obs_source_muted(source));
    rg_live_flag(f->live, ATTACHED, true);
}

static void *create(obs_data_t *s, obs_source_t *source)
{
    mask_filter *f = bzalloc(sizeof(*f));
    f->processor = rgmask_create(&f->personal);
    atomic_init(&f->texture, true);
    atomic_init(&f->reset, true);
    atomic_init(&f->fault, f->processor == NULL);
    f->source = source;
    audio_t *audio = obs_get_audio();
    f->live = rg_live_create(f->personal, audio ? audio_output_get_sample_rate(audio) : 0);
    rg_live_flag(f->live, FAULT, !f->processor);
    f->signals = obs_source_get_signal_handler(source);
    if (f->signals)
        signal_handler_connect(f->signals, "enable", mark_reset, f);
    update(f, s);
    if (!f->processor)
        blog(LOG_ERROR, "[Keyveil] Could not initialize the mask. Muting filter output.");
    if (!supported(obs_get_audio()))
        blog(LOG_WARNING, "[Keyveil] Filter mutes the mic unless OBS audio is set to 48 kHz.");
    return f;
}

static void destroy(void *data)
{
    mask_filter *f = data;
    if (f->signals)
        signal_handler_disconnect(f->signals, "enable", mark_reset, f);
    detached(f, NULL);
    rg_live_destroy(f->live);
    rgmask_destroy(f->processor);
    bfree(f);
}

static void info(obs_properties_t *p, const char *key, bool warning)
{
    obs_property_t *txt = obs_properties_add_text(p, key, obs_module_text(key), OBS_TEXT_INFO);
    obs_property_text_set_info_word_wrap(txt, true);
    if (warning)
        obs_property_text_set_info_type(txt, OBS_TEXT_INFO_WARNING);
}

static obs_properties_t *properties(void *data)
{
    mask_filter *f = data;
    obs_properties_t *p = obs_properties_create();
    if (f && atomic_load(&f->fault))
        info(p, "Fault", true);
    else if (!supported(obs_get_audio()))
        info(p, "Format", true);
    else
        info(p, "Description", false);
    if (f && f->processor)
        info(p, f->personal ? "PersonalModel" : "DefaultModel", false);
    obs_property_t *mode = obs_properties_add_list(p, "keyveil_mode", obs_module_text("Texture"),
                                                   OBS_COMBO_TYPE_LIST, OBS_COMBO_FORMAT_INT);
    obs_property_list_add_int(mode, obs_module_text("Replace"), 1);
    obs_property_list_add_int(mode, obs_module_text("Reduce"), 0);
    info(p, "Warning", true);
    return p;
}

static struct obs_audio_data *silence(mask_filter *f, struct obs_audio_data *a, size_t channels)
{
    atomic_store(&f->reset, true);
    for (size_t c = 0; c < channels; ++c)
        if (a->data[c])
            memset(a->data[c], 0, (size_t)a->frames * sizeof(float));
    return a;
}

static struct obs_audio_data *process(void *data, struct obs_audio_data *a)
{
    mask_filter *f = data;
    audio_t *audio = obs_get_audio();
    const size_t channels = audio ? audio_output_get_channels(audio) : 0;
    const uint32_t rate = audio ? audio_output_get_sample_rate(audio) : 0;
    if (!a || !channels || channels > MAX_AV_PLANES) {
        rg_live_packet(f->live, rate, 0.f, true);
        atomic_store(&f->reset, true);
        return NULL;
    }
    if (!supported(audio) || atomic_load(&f->fault) || !a->data[0]) {
        rg_live_packet(f->live, rate, 0.f, atomic_load(&f->fault) || !a->data[0]);
        return silence(f, a, channels);
    }

    bool reset = atomic_exchange(&f->reset, false);
    const bool texture = atomic_load(&f->texture);
    if (a->timestamp && f->next_time) {
        const uint64_t d = a->timestamp > f->next_time ? a->timestamp - f->next_time : f->next_time - a->timestamp;
        if (d > UINT64_C(100000000))
            reset = true;
    }
    f->next_time = a->timestamp ? a->timestamp + (uint64_t)a->frames * UINT64_C(1000000000) / 48000 : 0;
    const float *left = (const float *)a->data[0];
    const float *right = channels >= 2 ? (const float *)a->data[1] : NULL;
    float mono[480];
    float peak = 0.f;
    for (size_t i = 0; i < a->frames; i += 480) {
        const size_t n = a->frames - i < 480 ? a->frames - i : 480;
        for (size_t k = 0; k < n; k++) {
            mono[k] = right ? .5f * left[i+k] + .5f * right[i+k] : left[i+k];
            const float level = fabsf(mono[k]);
            if (level > peak && isfinite(level))
                peak = level;
        }
        if (!rgmask_process(f->processor, mono, n, texture, reset, a->frames)) {
            atomic_store(&f->fault, true);
            rg_live_packet(f->live, rate, 0.f, true);
            return silence(f, a, channels);
        }
        reset = false;
        for (size_t c = 0; c < channels; ++c)
            if (a->data[c])
                memcpy((float *)a->data[c] + i, mono, n * sizeof(float));
    }
    if (atomic_load(&f->reset))
        return silence(f, a, channels);
    if (a->frames)
        rg_live_packet(f->live, rate, peak, false);
    return a;
}

static struct obs_source_info filter_info = {
    .id = "replayguard_mask_v05",
    .type = OBS_SOURCE_TYPE_FILTER,
    .output_flags = OBS_SOURCE_AUDIO,
    .get_name = title,
    .create = create,
    .destroy = destroy,
    .get_defaults = defaults,
    .get_properties = properties,
    .update = update,
    .filter_audio = process,
    .filter_add = attached,
    .filter_remove = detached,
};

bool obs_module_load(void)
{
    obs_register_source(&filter_info);
    return true;
}
