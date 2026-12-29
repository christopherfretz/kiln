#line 1 "unit.cpp"
#define STR2(x) #x
#define STR(x) STR2(x)
namespace std {
struct source_location {
  struct __impl { const char* _M_file_name; const char* _M_function_name; unsigned _M_line; unsigned _M_column; };
  const __impl* at;
};
}
consteval std::source_location keep(const std::source_location::__impl* p) { return {p}; }

int own(std::source_location l = keep(__builtin_source_location()));
namespace appl {
const char* text() { static constexpr const char* p = STR(__LINE__); return p; }
const char* name() { static constexpr const char* p = __PRETTY_FUNCTION__; return p; }
int length() { return sizeof(__PRETTY_FUNCTION__); }
int written() { return own(); }
}
