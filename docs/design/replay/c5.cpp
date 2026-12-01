#ifdef POST
namespace n { struct S {}; } namespace m { int S(); }
#else
namespace n { struct S {}; int S(); } namespace m {}
#endif
using namespace n; using namespace m;
int q = sizeof(S());
