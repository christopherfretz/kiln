struct Y { bool operator==(const Y&) const = default; friend bool operator!=(const Y&, const Y&) = default; };
