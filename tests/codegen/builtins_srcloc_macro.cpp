// [support.srcloc.cons], [cpp.replace.general], spec/ast.md §5.8 "Position":
// the location builtins in a macro invocation lower to the position of the
// invocation's last token, directly and through a default argument.
namespace std { struct source_location { struct __impl { const char *_M_file_name; const char *_M_function_name; unsigned _M_line; unsigned _M_column; }; }; }
#define ID(...) __VA_ARGS__
#define OBJ __builtin_COLUMN()
unsigned l() { return ID(
  __builtin_LINE()
  ); }
unsigned c() { return ID( __builtin_COLUMN()  ); }
unsigned o() { return OBJ; }
const void *p() { return ID( __builtin_source_location()  ); }
unsigned dl(unsigned x = __builtin_LINE(), unsigned y = __builtin_COLUMN()) { return x + y; }
unsigned u() { return ID( ID( dl() )
  ); }
int bound() { static int a[ID( __builtin_COLUMN()  )]; return sizeof(a); }
