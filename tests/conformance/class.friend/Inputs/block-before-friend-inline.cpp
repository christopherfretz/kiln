// Second translation unit for block-before-friend-inline-two-tu-run.cpp.
extern "C" int h2(int) { return 1; }
namespace a2 { int h2(int) { return 2; } }
