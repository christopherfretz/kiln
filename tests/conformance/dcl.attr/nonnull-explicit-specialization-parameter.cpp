//@ expect: compile-ok
//@ strict-diags
//@ diag: 13:50 warning "nonnull parameter 'value' will evaluate to 'true' on first encounter"
//@ diag: 12:49 note "declared 'nonnull' here"
//@ diag: 16:70 warning "nonnull parameter 'p' will evaluate to 'true' on first encounter"
//@ diag: 16:48 note "declared 'nonnull' here"
//@ diag: 24:49 warning "nonnull parameter 'value' will evaluate to 'true' on first encounter"
//@ diag: 22:48 note "declared 'nonnull' here"
// [temp.expl.spec]/7 (WP-3996). A written specialization inherits the
// match's parameter attributes and can supply one of its own later.

template<class T> int first(T *p __attribute__((nonnull))) { return !!p; }
template<> int first<int>(int *value) { return !!value; }
template<class T> int late(T *p __attribute__((nonnull)));
template<> int late<int>(int *p);
template<> int late<int>(int *p __attribute__((nonnull))) { return !!p; }
int use(int *p) { return first(p) + late(p); }

template<class T> int latest(T *p);
template<class T> int latest(T *p __attribute__((nonnull))) { return !!p; }
template<> int latest<int>(int *value) { return !!value; }
template<class T> int both(T *p __attribute__((nonnull)));
template<class T> int both(T *p __attribute__((nonnull))) { return !!p; }
template<> int both<int>(int *value) { return !!value; }
