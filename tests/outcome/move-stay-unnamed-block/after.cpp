namespace app {
namespace {
int g() { return 9; }
int use() { return g(); }
}
}
namespace lib {
namespace {
int g() { return 1; }
}
}
namespace app {
namespace {
int h() { int g(); return g(); }
}
}
int main() { return app::h() * 10 + app::use(); }
