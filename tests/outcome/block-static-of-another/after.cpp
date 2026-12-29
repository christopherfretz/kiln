constexpr const int* q() { static constexpr int n = 2; return &n; }
const int* r = q();
