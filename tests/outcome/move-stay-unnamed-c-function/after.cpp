namespace legacy::proj {
namespace {
extern "C" { int ext_count_(int); }
}
}
namespace acme::proj {
namespace {
int use() { return legacy::proj::ext_count_(3); }
}
int run() { return use(); }
}
extern "C" int ext_count_(int x) { return x; }
int main() { return acme::proj::run(); }
