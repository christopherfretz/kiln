namespace lib {
namespace {
struct Box { static int get(); };
int Box::get() { return 7; }
int b() { return Box::get(); }
}
int g() { return b(); }
}
