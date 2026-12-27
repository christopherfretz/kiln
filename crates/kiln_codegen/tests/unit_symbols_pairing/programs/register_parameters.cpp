// The attribute `regparm`, which g++ writes before 16.
void take(void (__attribute__((regparm(2))) *)(int)) {}
template <class T> void t(T) {}
void use(void (__attribute__((regparm(1))) *f)(int)) { t(f); }
