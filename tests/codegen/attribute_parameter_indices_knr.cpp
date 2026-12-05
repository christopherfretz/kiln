// WP-4467: these C17 definitions supply named parameter types.
//@ args: -x c -std=c17 -Wno-deprecated-non-prototype
__attribute__((nonnull(1))) int kp(a) int *a; { return *a; }
__attribute__((alloc_size(1))) void *ks(n) unsigned n; { return 0; }
__attribute__((format(printf, 1, 0))) int kf(f) const char *f; { return f[0]; }
