#define S2(x) #x
#define S(x) S2(x)
#define C2(a, b) a##b
#define C(a, b) C2(a, b)
#define ID(x) x
struct T { char b[8]; };
#define NOTE(c) return __FILE__ ": " #c;
#define ETON(c) return #c " in " __FILE__;
#line 100 "unit.cpp"
const char* note() { NOTE(disk full) }
#line 100 "unit.cpp"
const char* note_first() { ETON(disk full) }
#line 9 "unit.cpp"
const char* moved() { return __FILE__ ":" S(__LINE__) ": " S2(alpha); }
#line 9 "unit.cpp"
const char* both() { return S(__LINE__) ": " S2(alpha); }
#line 100 "unit.cpp"
const char* touching() { return S(__LINE__) S2(alpha); }
#line 100 "unit.cpp"
const char* counter() { return __FILE__ ":" S(__COUNTER__); }
#line 100 "unit.cpp"
const char* counter_first() { return S(__COUNTER__) ":" __FILE__; }
#line 100 "unit.cpp"
const char* clock() { return __FILE__ " " __DATE__; }
#line 100 "unit.cpp"
const char* clock_first() { return __DATE__ " " __FILE__; }
#line 100 "unit.cpp"
const char* three() { return S(__LINE__) S2(alpha) __DATE__; }
#line 100 "unit.cpp"
const char* argument() { return ID(__FILE__ ": " S2(alpha)); }
#line 100 "unit.cpp"
const char8_t* utf8() { return u8"" __FILE__ S2(alpha); }
#line 100 "unit.cpp"
const wchar_t* wide() { return L"" __FILE__ S2(alpha); }
#line 100 "unit.cpp"
const wchar_t* wide_clock() { return L"" __FILE__ __DATE__; }
#line 100 "unit.cpp"
const char* raw() { return R"(at )" __FILE__ S2(alpha); }
#line 100 "unit.cpp"
const char* stored() { static constexpr const char* p = __FILE__ S2(alpha); return p; }
#line 100 "unit.cpp"
const char* passed_on() { return __extension__ (__FILE__ S2(alpha)); }
#line 100 "unit.cpp"
const char* order() { return "xy" S(ab); }
#line 100 "unit.cpp"
const char* order_table() { return S(__LINE__) S2(100); }
#line 9 "unit.cpp"
unsigned long array() { char a[40] = S(__LINE__) "x"; return sizeof a; }
#line 100 "unit.cpp"
const char* written() { return __FILE__ "a"; }
#line 100 "unit.cpp"
int bound() { T t = {S2(ab)}; return t.b[0]; }
