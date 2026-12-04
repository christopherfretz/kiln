#pragma once

using Callback = int (*)();

template<class T>
constexpr Callback get_callback(T, Callback callback = [] { return 8; }) {
  return callback;
}
