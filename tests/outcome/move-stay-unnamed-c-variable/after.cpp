namespace legacy {
namespace {
extern "C" { extern int ext_count_; }
}
}
namespace acme {
namespace {
int use() { return legacy::ext_count_; }
}
int run() { return use(); }
}
extern "C" int ext_count_ = 3;
int main() { return acme::run(); }
