namespace old {
namespace {
int a() { return 1; }
int x = a();
}
int b() { return a() + x; }
}
