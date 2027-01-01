namespace legacy {
namespace {
extern "C" { extern int ext_count_; }
int use() { return ext_count_; }
}
int run() { return use(); }
}
extern "C" int ext_count_ = 3;
int main() { return legacy::run(); }
