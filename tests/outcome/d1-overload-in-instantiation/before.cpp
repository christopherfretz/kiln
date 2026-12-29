namespace app { void put(int); }
namespace old {
void put(double);
template<class T> void emit(T v) { put(v); }
}
void use() { old::emit(1); }
