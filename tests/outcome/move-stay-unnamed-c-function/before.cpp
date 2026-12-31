namespace legacy::proj {
namespace {
extern "C" { int ext_count_(int); }
int use() { return ext_count_(3); }
}
int run() { return use(); }
}
extern "C" int ext_count_(int x) { return x; }
int main() { return legacy::proj::run(); }
