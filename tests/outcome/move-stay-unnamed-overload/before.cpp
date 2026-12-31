namespace lib {
namespace {
int helper(int) { return 1; }
int helper(long) { return 2; }
}
int g() { return helper(1); }
}
