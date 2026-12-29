constexpr const int* q() { static constexpr int n = 1; return &n; }
const int* r = q();
