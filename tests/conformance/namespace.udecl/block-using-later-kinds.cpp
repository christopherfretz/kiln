// [temp.nondep]/1, [namespace.udecl]: the targets of a block-scope
// using-declaration of a template whose qualifier is not dependent are those
// of the definition, so a declaration that follows the template, of whatever
// kind, neither conflicts with another declaration of the block nor makes the
// name ambiguous nor turns it into a namespace. Every program here is valid
// (WP-6501).
//@ expect: run
//@ stdout: 4 5 1 6 7 3 1 1 1 2
extern "C" int printf(const char *, ...);
namespace d {
struct s { int v = 1; };
struct t { int v = 1; };
}
// A class and a later variable or function: the block's own declaration
// hides the class, before and after the using-declaration.
template <class T> int variable(T) { using d::s; int s = 4; return s; }
template <class T> int variable_first(T) { int s = 5; using d::s; return s; }
template <class T> int elaborated(T) { using d::s; struct s x; return x.v; }
template <class T> int function(T) { using d::t; int t(T); return t(5); }
template <class T> int for_function(T) { using d::t; int t = 7; return t; }
template <class T> int enumerator(T) { using d::s; enum { s = 3 }; return s; }
template <class T> int alias(T) { using d::s; typedef d::s s; return s().v; }
// Two nominated namespaces, of which the second declares the name later.
namespace e { int w = 1; }
namespace h {}
namespace d { using namespace e; using namespace h; }
template <class T> int nominated(T) { using d::w; return w; }
// A name that is declared later as a namespace, or as a function.
namespace n {}
template <class T> int missing(T) {
  using n::later __attribute__((using_if_exists));
  using n::other __attribute__((using_if_exists));
  return 1;
}
template <class T> int missing_type(T) {
  using n::later __attribute__((using_if_exists));
  { struct later { int v = 2; }; return later().v; }
}
namespace d {
int s = 9;
int t(int);
}
namespace h { int w = 2; }
namespace n {
namespace later {}
int other(int);
}
int t(int x) { return x + 1; }
int main() {
  printf("%d %d %d %d %d %d %d %d %d %d\n", variable(1), variable_first(1), elaborated(1),
         function(1), for_function(1), enumerator(1), alias(1), nominated(1), missing(1),
         missing_type(1));
}
