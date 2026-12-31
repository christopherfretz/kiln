namespace lib {
namespace {
int helper(int) { return 1; }
}
}
namespace app {
namespace {
int helper(long) { return 2; }
}
int g() { return lib::helper(1); }
}
