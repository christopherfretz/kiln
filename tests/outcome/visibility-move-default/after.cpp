namespace lib __attribute__((visibility("default"))) {
struct K {
    static int count;
    static inline int twice = 2;
};
int K::count = 1;
inline int next() {
    static int n = 0;
    return ++n;
}
}
namespace neu {
int use() {
    return lib::K::count + lib::K::twice + lib::next();
}
}
