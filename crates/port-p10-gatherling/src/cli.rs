//! P10 — CLI surface (`--headless` + `serve`).

use crate::core::{self, EventSpec};
use crate::{Cli, Command};
use anyhow::Result;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::path::Path;

fn print_json(v: &Value) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(v)?);
    Ok(())
}

fn split_csv(s: &str) -> Vec<String> {
    s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()
}

pub fn dispatch(cli: &Cli, conn: &Connection, data_dir: &Path) -> Result<()> {
    let Some(cmd) = &cli.command else {
        return Err(anyhow::anyhow!("a subcommand is required (try --help)"));
    };
    let value: Value = match cmd {
        Command::Serve { .. } => return Err(anyhow::anyhow!("serve is handled by main")),
        Command::PlayerRegister {
            name,
            password,
            email,
            email_public,
            timezone,
            discord_id,
            discord_handle,
            mtgo,
            mtga,
            super_user,
        } => core::player_register(
            conn,
            name,
            password,
            email.as_deref(),
            *email_public,
            *timezone,
            discord_id.as_deref(),
            discord_handle.as_deref(),
            mtgo.as_deref(),
            mtga.as_deref(),
            *super_user,
        )?,
        Command::PlayerShow { name } => core::player_json(conn, name, None)?,
        Command::PlayerUpdate {
            name,
            email,
            email_public,
            timezone,
            discord_id,
            discord_handle,
            mtgo,
            mtga,
            verified,
            super_user,
        } => core::player_update(
            conn,
            name,
            email.as_deref(),
            email_public.as_ref().map(|v| *v != "0" && *v != "false"),
            *timezone,
            discord_id.as_deref(),
            discord_handle.as_deref(),
            mtgo.as_deref(),
            mtga.as_deref(),
            verified.as_ref().map(|v| *v != "0" && *v != "false"),
            super_user.as_ref().map(|v| *v != "0" && *v != "false"),
        )?,
        Command::PlayerApiKey { name } => core::player_generate_api_key(conn, name)?,
        Command::PlayersList => core::players_list(conn)?,
        Command::SeriesCreate {
            name,
            organizer,
            day,
            format,
            master_link,
            mtgo_room,
            inactive,
        } => core::series_create(
            conn,
            name,
            !*inactive,
            day,
            format.as_deref(),
            master_link.as_deref(),
            organizer.as_deref(),
            mtgo_room,
        )?,
        Command::SeriesShow { name } => core::repr_series(conn, name)?,
        Command::SeriesList => core::series_list(conn)?,
        Command::SeriesOrganizerAdd { series, player } => core::series_add_organizer(conn, series, player)?,
        Command::SeriesOrganizerRemove { series, player } => core::series_remove_organizer(conn, series, player)?,
        Command::SeriesBan { series, player, reason } => core::series_ban_player(conn, series, player, reason)?,
        Command::SeriesUnban { series, player } => core::series_unban_player(conn, series, player)?,
        Command::SeriesStandings { series, season } => core::series_season_standings(conn, series, *season)?,
        Command::SeriesSeasonPoints {
            series,
            season,
            event,
            player,
            adjustment,
            reason,
        } => core::set_season_points(conn, series, *season, event, player, *adjustment, reason)?,
        Command::EventCreate {
            name,
            series,
            season,
            number,
            format,
            host,
            cohost,
            start,
            mainrounds,
            mainstruct,
            finalrounds,
            finalstruct,
            kvalue,
            client,
            threadurl,
            metaurl,
            reporturl,
            prereg_allowed,
            player_reportable,
            player_reported_draws,
            player_editdecks,
            prereg_cap,
            private_decks,
            private_finals,
            late_entry_limit,
            private,
        } => {
            let spec = EventSpec {
                name: name.clone(),
                series: series.clone(),
                season: *season,
                number: *number,
                format: format.clone(),
                host: host.clone(),
                cohost: cohost.clone(),
                start: start.clone(),
                mainrounds: *mainrounds,
                mainstruct: mainstruct.clone(),
                finalrounds: *finalrounds,
                finalstruct: finalstruct.clone(),
                kvalue: *kvalue,
                client: *client,
                threadurl: threadurl.clone(),
                metaurl: metaurl.clone(),
                reporturl: reporturl.clone(),
                prereg_allowed: *prereg_allowed,
                player_reportable: *player_reportable,
                player_reported_draws: *player_reported_draws,
                player_editdecks: *player_editdecks,
                prereg_cap: *prereg_cap,
                private_decks: *private_decks,
                private_finals: *private_finals,
                late_entry_limit: *late_entry_limit,
                private: *private,
            };
            core::event_create(conn, &spec)?
        }
        Command::EventShow { event } => core::repr_event(conn, event)?,
        Command::EventList { series, format, season } => {
            core::event_list(conn, series.as_deref(), format.as_deref(), *season)?
        }
        Command::EventRegister {
            event,
            player,
            decklist,
            sideboard,
            deck_file,
            archetype,
            deck_name,
        } => {
            let deck_text = if let Some(path) = deck_file {
                Some(std::fs::read_to_string(path)?)
            } else {
                decklist.clone()
            };
            core::event_add_player(
                conn,
                event,
                player,
                deck_text.as_deref(),
                sideboard.as_deref(),
                archetype.as_deref(),
                deck_name.as_deref(),
            )?
        }
        Command::EventRemovePlayer { event, player } => core::event_remove_player(conn, event, player)?,
        Command::EventDrop { event, player, round } => core::event_drop_player(conn, event, player, *round)?,
        Command::EventUndrop { event, player } => core::event_undrop_player(conn, event, player)?,
        Command::EventStart { event, no_deck_check } => core::event_start(conn, event, !*no_deck_check)?,
        Command::EventReset { event } => core::event_reset(conn, event)?,
        Command::EventFinalize { event } => core::event_finalize(conn, event)?,
        Command::EventMedals { event, win, second, t4, t8 } => {
            core::event_set_finalists(
                conn,
                event,
                win,
                second.as_deref(),
                &split_csv(t4),
                &split_csv(t8),
            )?
        }
        Command::EventRepairRound { event } => core::event_repair_round(conn, event)?,
        Command::DeckShow { id } => core::repr_deck(conn, *id)?,
        Command::DeckValidate { id } => {
            let d = core::repr_deck(conn, *id)?;
            json!({
                "id": d.get("id"),
                "valid": d.get("valid"),
                "errors": d.get("errors"),
                "maindeck_count": d.get("maindeck_count"),
                "sideboard_count": d.get("sideboard_count")
            })
        }
        Command::DeckList { event } => {
            let exported = core::export_event(conn, event, "decks", "json")?;
            exported.get("decks").cloned().unwrap_or(Value::Null)
        }
        Command::PairRound { event } => core::pair_next_round(conn, event)?,
        Command::PairAdd {
            event,
            round,
            player_a,
            player_b,
            result,
        } => core::add_pairing(conn, event, *round, player_a, player_b, result)?,
        Command::MatchList { event, round } => {
            let name = core::event_canonical(conn, event)?;
            let mut matches = core::get_matches(conn, &name)?;
            if let Some(r) = round {
                matches.retain(|m| m["round"].as_i64() == Some(*r));
            }
            json!({"event": name, "matches": matches})
        }
        Command::MatchReport { match_id, player, result } => core::match_report(conn, *match_id, player, result)?,
        Command::Standings { event, recalculate } => core::event_standings(conn, event, *recalculate)?,
        Command::Rounds { event } => core::rounds_summary(conn, event)?,
        Command::RatingsCalc { event } => {
            if let Some(e) = event {
                core::calc_event_ratings(conn, e)?
            } else {
                core::calc_all_ratings(conn)?
            }
        }
        Command::RatingsShow { player, format, event } => {
            json!({"ratings": core::ratings_rows(conn, player.as_deref(), event.as_deref(), format.as_deref())?})
        }
        Command::JudgeCall {
            event,
            round,
            match_id,
            table,
            player,
            reason,
        } => core::judge_call_create(conn, event, *round, *match_id, table.as_deref(), player.as_deref(), reason)?,
        Command::JudgeList { event, status } => core::judge_calls_list(conn, event.as_deref(), status.as_deref())?,
        Command::JudgeResolve { id, resolution } => core::judge_call_resolve(conn, *id, resolution)?,
        Command::TimerStart { event, round, minutes } => core::timer_start(conn, event, *round, *minutes)?,
        Command::TimerStatus { event } => core::timer_status(conn, event)?,
        Command::TimerPause { event } => core::timer_pause(conn, event)?,
        Command::TimerResume { event } => core::timer_resume(conn, event)?,
        Command::TimerStop { event } => core::timer_stop(conn, event)?,
        Command::CoverageAdd { event, kind, player, note } => {
            core::coverage_add(conn, event, kind, player.as_deref(), note)?
        }
        Command::CoverageList { event } => core::coverage_list(conn, event)?,
        Command::Invite { event, player, message } => core::invite_queue(conn, data_dir, event, player, message)?,
        Command::Invitations { event } => core::invitations_list(conn, event)?,
        Command::Export { event, kind, format, out } => {
            core::export_to_file(conn, event, kind, format, out)?
        }
        Command::ImportCards { path } => core::import_cards(conn, data_dir, Path::new(path))?,
        Command::ImportEvent { path } => core::import_event_snapshot(conn, data_dir, Path::new(path))?,
        Command::CardsList => {
            let mut stmt = conn.prepare("SELECT name, type_line, rarity, set_code FROM cards ORDER BY lower(name)")?;
            let cards: Vec<Value> = stmt
                .query_map([], |r| {
                    Ok(json!({
                        "name": r.get::<_, String>(0)?,
                        "type_line": r.get::<_, String>(1)?,
                        "rarity": r.get::<_, Option<String>>(2)?,
                        "set": r.get::<_, Option<String>>(3)?
                    }))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            json!({"cards": cards, "count": cards.len()})
        }
    };
    print_json(&value)
}
