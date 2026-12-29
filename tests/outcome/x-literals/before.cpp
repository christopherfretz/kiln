double real() { return 1.5; }
float zero() { return 0.0f; }
const char* text() { return "abc"; }
const char16_t* wide() { return u"abc"; }
const char* own() { return __func__; }
const char* same() { return __PRETTY_FUNCTION__; }
double same_real() { return 0.1; }
