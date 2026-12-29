#line 1 "unit.cpp"
namespace std {
struct source_location {
  struct __impl { const char* _M_file_name; const char* _M_function_name; unsigned _M_line; unsigned _M_column; };
  const __impl* at;
  static consteval source_location current(decltype(__builtin_source_location()) p = __builtin_source_location()) { source_location l{}; l.at = p; return l; }
};
}
int where(int line = __builtin_LINE(), const char* f = __builtin_FUNCTION());
int column(int c = __builtin_COLUMN());
int file(const char* f = __builtin_FILE(), const char* n = __builtin_FILE_NAME());
int object(const std::source_location::__impl* p = __builtin_source_location());
int current(std::source_location l = std::source_location::current());


namespace app {
int lines() { return where(); }
int columns() { return    column(); }
int files() { return file(); }
int objects() { return object(); }
int currents() { return current(); }
int constant() { static constexpr std::source_location l = std::source_location::current(); return current(l); }
int number() { static constexpr int l = __builtin_LINE(); return l; }
}
