extern const int c;
template <class T> int v = c;
template int v<int>;
const int c = 5;
int main() { return v<int>; }
