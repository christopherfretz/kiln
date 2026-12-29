namespace o { int h(long) { return 1; } }
namespace acme { using o::h; int h(int) { return 2; } }
namespace legacy { using o::h; int f() { return h(1); } }
