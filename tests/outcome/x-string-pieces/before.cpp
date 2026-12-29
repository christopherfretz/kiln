#line 1 "unit.cpp"
#define S2(x) #x
#define S(x) S2(x)
#define CHECK(c) return "check A failed: " #c;
const char* file() { return "cannot open A: " __FILE__; }
const char* line() { return "error 17 at " S(__LINE__); }
const char* check(int x) { CHECK(x) }
const char* operand() { return "value of " S2(alpha) " is"; }
const char* after() { return S2(alpha) " is low"; }
const char* split() { return "a" "b" S2(alpha); }
const char* moved() { return "a" S2(b); }
const wchar_t* wide() { return L"wide \u00e9 " S2(alpha); }
const char16_t* narrow() { return "\U0001F600 A" u"" S2(alpha); }
const char* escaped() { return "tab\t" S2("q\n"); }
const char* raw() { return R"(raw \n)" S2(alpha); }
const char* spliced() { return "one \
two " S2(alpha); }
const char* stored() { static constexpr const char* p = "stored A " S2(alpha); return p; }
const char* pointed() { static constexpr const char* p = "stored " S2(alpha); return p; }
