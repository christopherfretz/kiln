double real() { return 1.25; }
float zero() { return -0.0f; }
const char* text() { return "abd"; }
const char16_t* wide() { return u"ab"; }
const char* own() { return __FUNCTION__; }
const char* same() { return __PRETTY_FUNCTION__; }
double same_real() { return 0.1; }
