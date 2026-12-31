namespace lib {
namespace {
struct Box { static int get(); };
int Box::get() { return 7; }
}
}
namespace app {
namespace {
int b() { return lib::Box::get(); }
}
int g() { return b(); }
}
