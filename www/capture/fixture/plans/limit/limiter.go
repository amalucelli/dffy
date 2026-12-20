package limit

import (
	"sync"
	"time"
)

// Store counts each key's requests per window.
type Store interface {
	Get(key string, window time.Time) int
	Set(key string, window time.Time, count int)
	Delete(key string)
}

// Limiter counts each key's requests per Window.
type Limiter struct {
	Window time.Duration
	Now    func() time.Time

	mu    sync.Mutex
	store Store
}

// New returns a limiter that keeps its counts in s.
func New(w time.Duration, s Store) *Limiter {
	return &Limiter{Window: w,
		store: s, Now: time.Now}
}

// RetryAfter is how long until key's window resets.
func (l *Limiter) RetryAfter(k string) time.Duration {
	start := l.Now().Truncate(l.Window)
	return start.Add(l.Window).Sub(l.Now())
}

// Take counts a request by key, unless it made limit of them
// in this window already. It returns how many are left, and
// whether this one may go on.
func (l *Limiter) Take(key string, limit int) (int, bool) {
	l.mu.Lock()
	defer l.mu.Unlock()

	start := l.Now().Truncate(l.Window)
	count := l.store.Get(key, start)
	if count >= limit {
		return 0, false
	}
	l.store.Set(key, start, count+1)
	return limit - count - 1, true
}

// Reset forgets every request key made.
func (l *Limiter) Reset(key string) {
	l.mu.Lock()
	defer l.mu.Unlock()
	l.store.Delete(key)
}
