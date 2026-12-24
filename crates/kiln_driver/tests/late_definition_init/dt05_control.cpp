struct A{ int x; constexpr A():x(1){} constexpr ~A(){} };
A v; const A c; constexpr A k; A arr[2];
int main() { return v.x+c.x+k.x+arr[1].x; }
