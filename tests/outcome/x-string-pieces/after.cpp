#line 1 "unit.cpp"
#define S2(x) #x
#define S(x) S2(x)
#define CHECK(c) return "check B failed: " #c;
const char* file() { return "cannot open B: " __FILE__; }
const char* line() { return "error 99 at " S(__LINE__); }
const char* check(int x) { CHECK(x) }
const char* operand() { return "value of " S2(gamma_2) " is"; }
const char* after() { return S2(alpha) " is high"; }
const char* split() { return "ab" S2(beta); }
const char* moved() { return "ab" S2(); }
const wchar_t* wide() { return L"wide é " S2(beta); }
const char16_t* narrow() { return "\U0001F600 B" u"" S2(alpha); }
const char* escaped() { return "tab\t" S2("r\n"); }
const char* raw() { return "raw \\n" S2(beta); }
const char* spliced() { return "one two " S2(beta); }
const char* stored() { static constexpr const char* p = "stored B " S2(alpha); return p; }
const char* pointed() { static constexpr const char* p = "stored " S2(beta); return p; }
