// [dcl.link]/6: a header's inline function declares a C library function in its
// body, then a namespace declares it with extern "C" and in a function body of
// its own: all name the C library's function. WP-6270.
//@ expect: run
//@ strict-diags
//@ stdout: f
//@ stdout: g
extern "C" { inline int f() { int puts(const char *); return puts("f"); } }
namespace app { extern "C" int puts(const char *); int g() { int puts(const char *); return puts("g"); } }
int main() { return f() + app::g() < 0; }
