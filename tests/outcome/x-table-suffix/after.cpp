#define S2(x) #x
#define S(x) S2(x)
#define C2(a, b) a##b
#define C(a, b) C2(a, b)
const char* operator""_s(const char*, unsigned long);
const wchar_t* operator""_s(const wchar_t*, unsigned long);
#line 100 "other_unit.cpp"
const char* longer() { return __FILE__ ""_s; }
#line 100 "efgh.cpp"
const char* as_long() { return __FILE__ ""_s; }
#line 100 "unit.cpp"
const char* line() { return S(__LINE__) ""_s; }
#line 100 "other_unit.cpp"
const char* text() { return S(beta) ""_s; }
#line 100 "other_unit.cpp"
const char* text_as_long() { return S(gamma) ""_s; }
#line 100 "other_unit.cpp"
const wchar_t* prefixed() { return C(L, __FILE__) L""_s; }
#line 100 "other_unit.cpp"
const char* second() { return "" __FILE__ ""_s; }
