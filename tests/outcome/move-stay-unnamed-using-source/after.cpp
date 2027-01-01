namespace legacy { namespace { int k = 3; } }
namespace acme { int f() { return 0; } }
namespace client { using legacy::k; int r() { return k; } }
int main() { return client::r(); }
