namespace acme {
namespace {
int ext_count_(int) { return 42; }
}
}
namespace legacy {
namespace {
extern "C" { int ext_count_(int); }
}
}
namespace acme {
namespace {
int use() { return ext_count_(3); }
}
int run() { return use(); }
}
extern "C" int ext_count_(int x) { return x; }
int main() { return acme::run(); }
