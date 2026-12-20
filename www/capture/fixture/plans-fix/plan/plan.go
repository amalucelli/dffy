// Package plan knows which plan each customer is on, and so
// how many requests they may make.
package plan

import (
	"encoding/json"
	"fmt"
	"os"
	"sync"
)

// Free is the plan of whoever sends no API key.
const Free = "free"

// Plan is what a customer pays for.
type Plan struct {
	// Limit is how many requests it allows in a window.
	Limit int `json:"limit"`
}

// Customer is who an API key belongs to.
type Customer struct {
	Name string `json:"name"`
	Plan string `json:"plan"`
}

// file is a plans file: the plans by name, and the
// customers by their API key.
type file struct {
	Plans     map[string]Plan     `json:"plans"`
	Customers map[string]Customer `json:"customers"`
}

// Book answers who is on which plan, from a plans file.
type Book struct {
	path string

	mu   sync.RWMutex
	file file
}

// Open reads the plans file at path.
func Open(path string) (*Book, error) {
	b := &Book{path: path}
	if err := b.Reload(); err != nil {
		return nil, err
	}
	return b, nil
}

// Reload reads the plans file again. With anything wrong
// in it, the book stays as it was.
func (b *Book) Reload() error {
	data, err := os.ReadFile(b.path)
	if err != nil {
		return err
	}
	var f file
	if err := json.Unmarshal(data, &f); err != nil {
		return fmt.Errorf("%s: %w", b.path, err)
	}
	if err := f.check(); err != nil {
		return fmt.Errorf("%s: %w", b.path, err)
	}
	b.mu.Lock()
	defer b.mu.Unlock()
	b.file = f
	return nil
}

// Free is the plan of whoever sends no API key.
func (b *Book) Free() Plan {
	b.mu.RLock()
	defer b.mu.RUnlock()
	return b.file.Plans[Free]
}

// Find returns whose key it is and the plan they're on.
func (b *Book) Find(key string) (Customer, Plan, bool) {
	b.mu.RLock()
	defer b.mu.RUnlock()
	c, ok := b.file.Customers[key]
	return c, b.file.Plans[c.Plan], ok
}

// check finds a customer on a plan that doesn't exist, and
// a file without a free plan.
func (f file) check() error {
	if _, ok := f.Plans[Free]; !ok {
		return fmt.Errorf("no %q plan", Free)
	}
	for name, p := range f.Plans {
		if p.Limit <= 0 {
			return fmt.Errorf("the %q plan has no limit", name)
		}
	}
	for _, c := range f.Customers {
		if _, ok := f.Plans[c.Plan]; !ok {
			return fmt.Errorf("%s is on %q, which is no plan", c.Name, c.Plan)
		}
	}
	return nil
}
