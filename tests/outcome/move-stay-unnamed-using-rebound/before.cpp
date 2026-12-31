namespace acme { int k = 9; }
namespace legacy { namespace { int k = 3; } int f() { return 0; } }
namespace client { using legacy::k; int r() { return k; } }
int main() { return client::r(); }
