#include <obs-module.h>
OBS_DECLARE_MODULE()
bool obs_module_load(void) { return obs_get_version() == LIBOBS_API_VER; }
#ifdef CHECK_API
#include <stdio.h>
int main(void) {
    printf("header 0x%08x library 0x%08x (%s)\n", obs_module_ver(), obs_get_version(), obs_get_version_string());
    return !obs_module_load();
}
#endif
