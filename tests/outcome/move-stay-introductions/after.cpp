namespace old::pkg { struct Keep; }

namespace app::pkg {
inline namespace v { int value() { return 7; } }
namespace { using namespace v; using v::value; }
static union { int i; double d; };
enum { first, last };
int use(old::pkg::Keep*) { return value(); }
}
