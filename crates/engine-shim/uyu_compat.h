/* Force-included in front of every EPANET / SWMM translation unit.
 *
 * The upstream engines are compiled unmodified. This header only adapts the
 * C runtime they call:
 *
 *  - On Windows the narrow CRT file functions interpret paths in the active
 *    ANSI code page, so a model stored under a name such as
 *    "C:\Users\Ömer\Şebeke.inp" cannot be opened. Every narrow path the Rust
 *    side hands to the engines is UTF-8; these wrappers convert it to UTF-16
 *    and call the wide CRT function instead.
 *
 * All helpers are `static` so that EPANET and SWMM can both be linked into one
 * binary without sharing symbols.
 */
#ifndef UYU_COMPAT_H
#define UYU_COMPAT_H

#ifdef _WIN32

#ifndef _CRT_SECURE_NO_WARNINGS
#define _CRT_SECURE_NO_WARNINGS
#endif
#ifndef _CRT_NONSTDC_NO_WARNINGS
#define _CRT_NONSTDC_NO_WARNINGS
#endif

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>
#include <direct.h>
#include <errno.h>

/* Declared by hand: including <windows.h> here would leak macros into the engines. */
__declspec(dllimport) int __stdcall MultiByteToWideChar(
    unsigned int, unsigned long, const char *, int, wchar_t *, int);
__declspec(dllimport) int __stdcall WideCharToMultiByte(
    unsigned int, unsigned long, const wchar_t *, int, char *, int, const char *, int *);

#define UYU_CP_UTF8 65001u
#define UYU_MB_ERR_INVALID_CHARS 0x00000008ul

static wchar_t *uyu_widen(const char *s)
{
    int n;
    unsigned int cp = UYU_CP_UTF8;
    unsigned long flags = UYU_MB_ERR_INVALID_CHARS;
    wchar_t *w;
    if (s == NULL) return NULL;
    n = MultiByteToWideChar(cp, flags, s, -1, NULL, 0);
    if (n <= 0)
    {
        /* Not valid UTF-8 (e.g. a file name written inside an old .inp): use the ANSI page. */
        cp = 0u;
        flags = 0ul;
        n = MultiByteToWideChar(cp, flags, s, -1, NULL, 0);
        if (n <= 0) return NULL;
    }
    w = (wchar_t *)malloc((size_t)n * sizeof(wchar_t));
    if (w == NULL) return NULL;
    if (MultiByteToWideChar(cp, flags, s, -1, w, n) <= 0)
    {
        free(w);
        return NULL;
    }
    return w;
}

static FILE *uyu_fopen(const char *name, const char *mode)
{
    FILE *f = NULL;
    wchar_t *wn = uyu_widen(name);
    wchar_t *wm = uyu_widen(mode);
    if (wn != NULL && wm != NULL) f = _wfopen(wn, wm);
    free(wn);
    free(wm);
    return f;
}

static int uyu_fopen_s(FILE **f, const char *name, const char *mode)
{
    if (f == NULL) return EINVAL;
    *f = uyu_fopen(name, mode);
    return (*f == NULL) ? (errno != 0 ? errno : ENOENT) : 0;
}

static int uyu_remove(const char *name)
{
    int rc = -1;
    wchar_t *wn;
    if (name == NULL || name[0] == '\0') return -1;
    wn = uyu_widen(name);
    if (wn != NULL) rc = _wremove(wn);
    free(wn);
    return rc;
}

static int uyu_mkdir(const char *name)
{
    int rc = -1;
    wchar_t *wn = uyu_widen(name);
    if (wn != NULL) rc = _wmkdir(wn);
    free(wn);
    return rc;
}

static char *uyu_tempnam(const char *dir, const char *prefix)
{
    char *out = NULL;
    wchar_t *wd = uyu_widen(dir);
    wchar_t *wp = uyu_widen(prefix);
    wchar_t *wide = _wtempnam(wd, wp);
    if (wide != NULL)
    {
        int n = WideCharToMultiByte(UYU_CP_UTF8, 0ul, wide, -1, NULL, 0, NULL, NULL);
        if (n > 0)
        {
            out = (char *)malloc((size_t)n);
            if (out != NULL &&
                WideCharToMultiByte(UYU_CP_UTF8, 0ul, wide, -1, out, n, NULL, NULL) <= 0)
            {
                free(out);
                out = NULL;
            }
        }
        free(wide);
    }
    free(wd);
    free(wp);
    return out;
}

#define fopen uyu_fopen
#define fopen_s uyu_fopen_s
#define remove uyu_remove
#define _mkdir uyu_mkdir
#define _tempnam uyu_tempnam

#endif /* _WIN32 */
#endif /* UYU_COMPAT_H */
