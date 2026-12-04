-- The users' names, as the system's proxy last gave them with their requests (see `user.rs`): the
-- system prompt tells the model whose session it is, e.g. for the `user` of a notification, also
-- in runs no request of the user's started.
CREATE TABLE usernames (
    user_id INTEGER PRIMARY KEY,
    username TEXT NOT NULL
);
