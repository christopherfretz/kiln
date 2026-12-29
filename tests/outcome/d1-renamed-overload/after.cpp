namespace app { void put(int); }
namespace app {
void put(double);
template<class T> void emit(T v) { put(v); }
}
void use() { app::emit(1); }
