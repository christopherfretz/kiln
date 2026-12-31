namespace acme::proj {
const struct { int id; bool on; } DATA[] = { {1, true}, {2, false} };
int count() {
    int n = 0;
    for (const auto& d : DATA) n += d.on;
    return n;
}
}
int main() { return acme::proj::count() - 1; }
