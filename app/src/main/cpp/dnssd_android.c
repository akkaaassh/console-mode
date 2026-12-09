/*
 * Android backend for UxPlay's dnssd API.
 *
 * Instead of talking to Avahi/mDNSResponder, this backend builds the RAOP and
 * AirPlay TXT records exactly like UxPlay's dns_sd backend does, then hands
 * them to Java (NsdManager) through android_dnssd_register(), which is
 * implemented in airplay_jni.cpp.
 *
 * Licensed under the GNU LGPL v2.1 or later, like the file it replaces.
 */

#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "dnssd.h"
#include "dnssdint.h"
#include "utils.h"

#define MAX_SERVNAME 256
#define MAX_TXT_ITEMS 32
#define MAX_TXT_BYTES 1024

/* implemented in airplay_jni.cpp */
extern int android_dnssd_register(const char *type, const char *name, unsigned short port,
                                  int count, const char **keys, const char **values);
extern void android_dnssd_unregister(const char *type);

typedef struct txt_s {
    int count;
    char *keys[MAX_TXT_ITEMS];
    char *values[MAX_TXT_ITEMS];
    unsigned char raw[MAX_TXT_BYTES];
    int raw_len;
} txt_t;

typedef struct dnssd_private_s {
    txt_t raop;
    txt_t airplay;
    int raop_registered;
    int airplay_registered;
} dnssd_private_t;

static void txt_clear(txt_t *txt) {
    for (int i = 0; i < txt->count; i++) {
        free(txt->keys[i]);
        free(txt->values[i]);
    }
    memset(txt, 0, sizeof(*txt));
}

static void txt_set(txt_t *txt, const char *key, const char *value) {
    if (txt->count >= MAX_TXT_ITEMS) return;
    int klen = (int) strlen(key);
    int vlen = (int) strlen(value);
    if (klen + 1 + vlen > 255 || txt->raw_len + 1 + klen + 1 + vlen > MAX_TXT_BYTES) return;
    txt->keys[txt->count] = strdup(key);
    txt->values[txt->count] = strdup(value);
    txt->count++;
    /* raw DNS TXT format: <len>key=value */
    txt->raw[txt->raw_len++] = (unsigned char) (klen + 1 + vlen);
    memcpy(txt->raw + txt->raw_len, key, klen);
    txt->raw_len += klen;
    txt->raw[txt->raw_len++] = '=';
    memcpy(txt->raw + txt->raw_len, value, vlen);
    txt->raw_len += vlen;
}

void *dnssd_private_init(dnssd_t *dnssd_public, int *error) {
    (void) dnssd_public;
    dnssd_private_t *priv = (dnssd_private_t *) calloc(1, sizeof(dnssd_private_t));
    if (!priv && error) *error = DNSSD_ERROR_OUTOFMEM;
    return priv;
}

void dnssd_private_unregister(void *dnssd_private) {
    dnssd_private_t *priv = (dnssd_private_t *) dnssd_private;
    if (!priv) return;
    if (priv->raop_registered) {
        android_dnssd_unregister("_raop._tcp");
        priv->raop_registered = 0;
    }
    if (priv->airplay_registered) {
        android_dnssd_unregister("_airplay._tcp");
        priv->airplay_registered = 0;
    }
}

void dnssd_private_destroy(void *dnssd_private) {
    dnssd_private_t *priv = (dnssd_private_t *) dnssd_private;
    if (!priv) return;
    dnssd_private_unregister(priv);
    txt_clear(&priv->raop);
    txt_clear(&priv->airplay);
    free(priv);
}

void dnssd_error_text(int *error, const char *appname) {
    (void) appname;
    fprintf(stderr, "dnssd error %d\n", error ? *error : -1);
}

int dnssd_register_raop(dnssd_t *dnssd_public, unsigned short port) {
    assert(dnssd_public && dnssd_public->dnssd_private);
    dnssd_private_t *priv = (dnssd_private_t *) dnssd_public->dnssd_private;
    char servname[MAX_SERVNAME];
    char features[22] = {0};

    if (priv->raop_registered) {
        android_dnssd_unregister("_raop._tcp");
        priv->raop_registered = 0;
    }
    txt_clear(&priv->raop);

    snprintf(features, sizeof(features), "0x%X,0x%X", dnssd_public->features1, dnssd_public->features2);
    if (utils_hwaddr_raop(servname, sizeof(servname), dnssd_public->hw_addr, dnssd_public->hw_addr_len) < 0) {
        return -1;
    }
    if (sizeof(servname) < strlen(servname) + 1 + dnssd_public->name_len + 1) {
        return -2;
    }
    strncat(servname, "@", sizeof(servname) - strlen(servname) - 1);
    strncat(servname, dnssd_public->name, sizeof(servname) - strlen(servname) - 1);

    txt_t *t = &priv->raop;
    txt_set(t, "ch", RAOP_CH);
    txt_set(t, "cn", RAOP_CN);
    txt_set(t, "da", RAOP_DA);
    txt_set(t, "et", RAOP_ET);
    txt_set(t, "vv", RAOP_VV);
    txt_set(t, "ft", features);
    txt_set(t, "am", GLOBAL_MODEL);
    txt_set(t, "md", RAOP_MD);
    txt_set(t, "rhd", RAOP_RHD);
    switch (dnssd_public->pin_pw) {
    case 1:
        txt_set(t, "pw", "true");
        txt_set(t, "sf", "0x8c");
        break;
    case 2:
    case 3:
        txt_set(t, "pw", "true");
        txt_set(t, "sf", "0x84");
        break;
    default:
        txt_set(t, "pw", "false");
        txt_set(t, "sf", RAOP_SF);
        break;
    }
    txt_set(t, "sr", RAOP_SR);
    txt_set(t, "ss", RAOP_SS);
    txt_set(t, "sv", RAOP_SV);
    txt_set(t, "tp", RAOP_TP);
    txt_set(t, "txtvers", RAOP_TXTVERS);
    txt_set(t, "vs", RAOP_VS);
    txt_set(t, "vn", RAOP_VN);
    txt_set(t, "pk", dnssd_public->pk ? dnssd_public->pk : "");

    int ret = android_dnssd_register("_raop._tcp", servname, port, t->count,
                                     (const char **) t->keys, (const char **) t->values);
    priv->raop_registered = (ret == 0);
    return ret;
}

int dnssd_register_airplay(dnssd_t *dnssd_public, unsigned short port) {
    assert(dnssd_public && dnssd_public->dnssd_private);
    dnssd_private_t *priv = (dnssd_private_t *) dnssd_public->dnssd_private;
    char device_id[3 * MAX_HWADDR_LEN];
    char features[22] = {0};

    if (priv->airplay_registered) {
        android_dnssd_unregister("_airplay._tcp");
        priv->airplay_registered = 0;
    }
    txt_clear(&priv->airplay);

    snprintf(features, sizeof(features), "0x%X,0x%X", dnssd_public->features1, dnssd_public->features2);
    if (utils_hwaddr_airplay(device_id, sizeof(device_id), dnssd_public->hw_addr, dnssd_public->hw_addr_len) < 0) {
        return -1;
    }

    txt_t *t = &priv->airplay;
    txt_set(t, "deviceid", device_id);
    txt_set(t, "features", features);
    txt_set(t, "pw", (dnssd_public->pin_pw == 0) ? "false" : "true");
    txt_set(t, "flags", "0x4");
    txt_set(t, "model", GLOBAL_MODEL);
    txt_set(t, "pk", dnssd_public->pk ? dnssd_public->pk : "");
    txt_set(t, "pi", AIRPLAY_PI);
    txt_set(t, "srcvers", AIRPLAY_SRCVERS);
    txt_set(t, "vv", AIRPLAY_VV);

    int ret = android_dnssd_register("_airplay._tcp", dnssd_public->name, port, t->count,
                                     (const char **) t->keys, (const char **) t->values);
    priv->airplay_registered = (ret == 0);
    return ret;
}

void dnssd_unregister_raop(dnssd_t *dnssd_public) {
    dnssd_private_t *priv = (dnssd_private_t *) dnssd_public->dnssd_private;
    if (priv && priv->raop_registered) {
        android_dnssd_unregister("_raop._tcp");
        priv->raop_registered = 0;
    }
}

void dnssd_unregister_airplay(dnssd_t *dnssd_public) {
    dnssd_private_t *priv = (dnssd_private_t *) dnssd_public->dnssd_private;
    if (priv && priv->airplay_registered) {
        android_dnssd_unregister("_airplay._tcp");
        priv->airplay_registered = 0;
    }
}

const char *dnssd_get_raop_txt(dnssd_t *dnssd_public, int *length) {
    dnssd_private_t *priv = (dnssd_private_t *) dnssd_public->dnssd_private;
    *length = priv->raop.raw_len;
    return (const char *) priv->raop.raw;
}

const char *dnssd_get_airplay_txt(dnssd_t *dnssd_public, int *length) {
    dnssd_private_t *priv = (dnssd_private_t *) dnssd_public->dnssd_private;
    *length = priv->airplay.raw_len;
    return (const char *) priv->airplay.raw;
}

int dnssd_get_service_fd(dnssd_t *dnssd, int service) {
    (void) dnssd; (void) service;
    return -1;   /* NsdManager runs its own responder: nothing to service here */
}

int dnssd_process_service(dnssd_t *dnssd, int service) {
    (void) dnssd; (void) service;
    return 0;
}
