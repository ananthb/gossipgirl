module Page.Account exposing (Model, Msg(..), OutMsg(..), init, update, view)

{-| Account, Orgs, lightweight Org focus filter, and Prepaid Billing (1,000 credits = $1 USD / 100 INR).
-}

import Api
import Html exposing (Html, a, button, div, form, h2, h3, input, label, option, p, select, span, table, tbody, td, text, th, thead, tr)
import Html.Attributes exposing (class, colspan, disabled, href, placeholder, required, selected, type_, value)
import Html.Events exposing (onClick, onInput, onSubmit)
import Http
import RemoteData exposing (WebData)
import Types exposing (Bootstrap, Org, OrgBilling)
import Ui


type alias Model =
    { showCreateOrg : Bool
    , newOrgName : String
    , newOrgCurrency : String
    , savingOrg : Bool
    , editingOrgId : Maybe String
    , editOrgName : String
    , editOrgCurrency : String
    , savingEditOrg : Bool
    , billingOrgId : Maybe String
    , billing : WebData OrgBilling
    , orderCredits : Int
    , ordering : Bool
    , feedback : Maybe ( String, String )
    }


type Msg
    = ToggleCreateOrg
    | SetNewOrgName String
    | SetNewOrgCurrency String
    | SubmitCreateOrg
    | CreatedOrg (Result Http.Error Org)
    | StartEditOrg Org
    | SetEditOrgName String
    | SetEditOrgCurrency String
    | CancelEditOrg
    | SubmitEditOrg String
    | UpdatedOrg (Result Http.Error ())
    | SelectBillingOrg String
    | GotBilling (Result Http.Error OrgBilling)
    | SetOrderCredits String
    | SubmitOrder String String
    | CreatedOrder (Result Http.Error String)
    | FocusOrg String
    | DismissFeedback


type OutMsg
    = NoOut
    | SelectOrg String
    | RefreshBootstrap


init : Model
init =
    { showCreateOrg = False
    , newOrgName = ""
    , newOrgCurrency = "USD"
    , savingOrg = False
    , editingOrgId = Nothing
    , editOrgName = ""
    , editOrgCurrency = "USD"
    , savingEditOrg = False
    , billingOrgId = Nothing
    , billing = RemoteData.NotAsked
    , orderCredits = 1000
    , ordering = False
    , feedback = Nothing
    }


update : Msg -> Model -> ( Model, Cmd Msg, OutMsg )
update msg model =
    case msg of
        ToggleCreateOrg ->
            ( { model | showCreateOrg = not model.showCreateOrg, feedback = Nothing }, Cmd.none, NoOut )

        SetNewOrgName v ->
            ( { model | newOrgName = v }, Cmd.none, NoOut )

        SetNewOrgCurrency v ->
            ( { model | newOrgCurrency = v }, Cmd.none, NoOut )

        SubmitCreateOrg ->
            ( { model | savingOrg = True, feedback = Nothing }
            , Api.createOrg { name = String.trim model.newOrgName, currency = model.newOrgCurrency } CreatedOrg
            , NoOut
            )

        CreatedOrg (Ok org) ->
            ( { model
                | savingOrg = False
                , showCreateOrg = False
                , newOrgName = ""
                , feedback = Just ( "alert-ok", "Org \"" ++ org.name ++ "\" created." )
              }
            , Cmd.none
            , RefreshBootstrap
            )

        CreatedOrg (Err err) ->
            ( { model | savingOrg = False, feedback = Just ( "alert-bad", Api.httpErrorToString err ) }
            , Cmd.none
            , NoOut
            )

        StartEditOrg org ->
            if model.editingOrgId == Just org.id then
                ( { model | editingOrgId = Nothing, editOrgName = "", editOrgCurrency = "USD" }, Cmd.none, NoOut )

            else
                ( { model
                    | editingOrgId = Just org.id
                    , editOrgName = org.name
                    , editOrgCurrency = org.currency
                    , feedback = Nothing
                  }
                , Cmd.none
                , NoOut
                )

        SetEditOrgName v ->
            ( { model | editOrgName = v }, Cmd.none, NoOut )

        SetEditOrgCurrency v ->
            ( { model | editOrgCurrency = v }, Cmd.none, NoOut )

        CancelEditOrg ->
            ( { model | editingOrgId = Nothing, editOrgName = "", editOrgCurrency = "USD" }, Cmd.none, NoOut )

        SubmitEditOrg orgId ->
            let
                trimmed =
                    String.trim model.editOrgName
            in
            if String.isEmpty trimmed then
                ( { model | feedback = Just ( "alert-bad", "Org name cannot be empty." ) }, Cmd.none, NoOut )

            else
                ( { model | savingEditOrg = True, feedback = Nothing }
                , Api.updateOrg orgId { name = trimmed, currency = model.editOrgCurrency } UpdatedOrg
                , NoOut
                )

        UpdatedOrg (Ok ()) ->
            ( { model
                | savingEditOrg = False
                , editingOrgId = Nothing
                , editOrgName = ""
                , feedback = Just ( "alert-ok", "Org settings updated." )
              }
            , Cmd.none
            , RefreshBootstrap
            )

        UpdatedOrg (Err err) ->
            ( { model | savingEditOrg = False, feedback = Just ( "alert-bad", Api.httpErrorToString err ) }
            , Cmd.none
            , NoOut
            )

        SelectBillingOrg orgId ->
            if model.billingOrgId == Just orgId then
                ( { model | billingOrgId = Nothing, billing = RemoteData.NotAsked }, Cmd.none, NoOut )

            else
                ( { model | billingOrgId = Just orgId, billing = RemoteData.Loading, feedback = Nothing }
                , Api.getOrgBilling orgId GotBilling
                , NoOut
                )

        GotBilling result ->
            ( { model | billing = RemoteData.fromResult result }, Cmd.none, NoOut )

        SetOrderCredits raw ->
            ( { model | orderCredits = String.toInt raw |> Maybe.withDefault 1000 }, Cmd.none, NoOut )

        SubmitOrder orgId currency ->
            ( { model | ordering = True, feedback = Nothing }
            , Api.createBillingOrder orgId { credits = model.orderCredits, currency = currency } CreatedOrder
            , NoOut
            )

        CreatedOrder (Ok orderId) ->
            ( { model
                | ordering = False
                , feedback = Just ( "alert-ok", "Razorpay order created (" ++ orderId ++ "). Complete payment to credit your org." )
              }
            , Cmd.none
            , NoOut
            )

        CreatedOrder (Err err) ->
            ( { model | ordering = False, feedback = Just ( "alert-bad", Api.httpErrorToString err ) }
            , Cmd.none
            , NoOut
            )

        FocusOrg orgId ->
            ( model, Cmd.none, SelectOrg orgId )

        DismissFeedback ->
            ( { model | feedback = Nothing }, Cmd.none, NoOut )


view : Bootstrap -> String -> Model -> Html Msg
view bs activeOrgId model =
    div [ class "page-wrap" ]
        [ Ui.pageHeader
            "Account & Billing"
            "Manage your orgs and prepaid email credits (1,000 credits = $1 USD / ₹100 INR)."
            [ button [ type_ "button", class "btn btn-primary", onClick ToggleCreateOrg ]
                [ text
                    (if model.showCreateOrg then
                        "Cancel"

                     else
                        "New Org"
                    )
                ]
            ]
        , case model.feedback of
            Just ( variant, message ) ->
                Ui.alertBanner variant message (Just DismissFeedback)

            Nothing ->
                text ""
        , if model.showCreateOrg then
            viewCreateOrgForm model

          else
            text ""
        , viewOrgsCard bs.orgs activeOrgId model
        , case model.billingOrgId of
            Just _ ->
                viewBillingCard model

            Nothing ->
                text ""
        , if not (String.isEmpty bs.supportEmail) then
            div [ class "card" ]
                [ h2 [] [ text "Support" ]
                , p [ class "muted small" ]
                    [ text "Email support is available at "
                    , a [ href ("mailto:" ++ bs.supportEmail) ] [ text bs.supportEmail ]
                    , text "."
                    ]
                ]

          else
            text ""
        ]


viewCreateOrgForm : Model -> Html Msg
viewCreateOrgForm model =
    div [ class "card" ]
        [ h2 [] [ text "Create Org" ]
        , form [ onSubmit SubmitCreateOrg ]
            [ div [ class "form-grid" ]
                [ div [ class "field" ]
                    [ label [] [ text "Org Name" ]
                    , input [ class "input", type_ "text", required True, placeholder "Acme Publications", value model.newOrgName, onInput SetNewOrgName ] []
                    ]
                , div [ class "field" ]
                    [ label [] [ text "Billing Currency" ]
                    , select [ class "select", onInput SetNewOrgCurrency ]
                        [ option [ value "USD", selected (model.newOrgCurrency == "USD") ] [ text "USD ($1 per 1,000 credits)" ]
                        , option [ value "INR", selected (model.newOrgCurrency == "INR") ] [ text "INR (₹100 per 1,000 credits)" ]
                        ]
                    ]
                ]
            , div [ class "form-actions" ]
                [ button [ type_ "button", class "btn", onClick ToggleCreateOrg ] [ text "Cancel" ]
                , button [ type_ "submit", class "btn btn-primary", disabled model.savingOrg ]
                    [ text
                        (if model.savingOrg then
                            "Creating…"

                         else
                            "Create Org"
                        )
                    ]
                ]
            ]
        ]


viewOrgsCard : List Org -> String -> Model -> Html Msg
viewOrgsCard orgs activeOrgId model =
    div [ class "card" ]
        [ div [ class "card-header" ]
            [ div []
                [ h2 [] [ text "Your Orgs" ]
                , p [ class "muted small" ] [ text "Use the org switcher at the top to switch orgs, or manage prepaid credits below." ]
                ]
            ]
        , if List.isEmpty orgs then
            Ui.emptyState "You do not belong to any org yet. Create one above."

          else
            div [ class "table-wrap" ]
                [ table []
                    [ thead []
                        [ tr []
                            [ th [] [ text "Org" ]
                            , th [] [ text "Grants" ]
                            , th [] [ text "Credits" ]
                            , th [] [ text "Actions" ]
                            ]
                        ]
                    , tbody [] (List.concatMap (viewOrgRows activeOrgId model) orgs)
                    ]
                ]
        ]


viewOrgRows : String -> Model -> Org -> List (Html Msg)
viewOrgRows activeOrgId model org =
    let
        isActive =
            activeOrgId == org.id

        isBillingOpen =
            model.billingOrgId == Just org.id

        isEditing =
            model.editingOrgId == Just org.id
    in
    tr []
        [ td []
            [ div [] [ text org.name ]
            , span [ class "mono small muted" ] [ text (org.slug ++ " · " ++ org.currency) ]
            ]
        , td []
            [ div [ class "row-actions" ]
                [ if org.canAdmin then
                    Ui.badge "badge-ok" "admin"

                  else
                    text ""
                , if org.canBilling then
                    Ui.badge "" "billing"

                  else
                    text ""
                , if not org.canAdmin && not org.canBilling then
                    Ui.badge "" "member"

                  else
                    text ""
                ]
            ]
        , td []
            [ if org.billingExempt then
                Ui.badge "badge-ok" "exempt"

              else
                span [ class "mono" ] [ text (String.fromInt org.creditsBalance) ]
            ]
        , td []
            [ div [ class "row-actions" ]
                [ if isActive then
                    Ui.badge "badge-ok" "Active"

                  else
                    button
                        [ type_ "button"
                        , class "btn btn-sm"
                        , onClick (FocusOrg org.id)
                        ]
                        [ text "Switch" ]
                , if org.canAdmin then
                    button [ type_ "button", class "btn btn-sm", onClick (StartEditOrg org) ]
                        [ text
                            (if isEditing then
                                "Close"

                             else
                                "Edit"
                            )
                        ]

                  else
                    text ""
                , if org.canBilling then
                    button [ type_ "button", class "btn btn-sm", onClick (SelectBillingOrg org.id) ]
                        [ text
                            (if isBillingOpen then
                                "Hide Billing"

                             else
                                "Billing"
                            )
                        ]

                  else
                    text ""
                ]
            ]
        ]
        :: (if org.canAdmin && isEditing then
                [ tr [ class "detail-row" ]
                    [ td [ colspan 4 ]
                        [ div [ class "detail-panel" ]
                            [ form [ onSubmit (SubmitEditOrg org.id) ]
                                [ div [ class "form-grid" ]
                                    [ div [ class "field" ]
                                        [ label [] [ text "Org Name" ]
                                        , input [ class "input", type_ "text", required True, value model.editOrgName, onInput SetEditOrgName ] []
                                        ]
                                    , div [ class "field" ]
                                        [ label [] [ text "Billing Currency" ]
                                        , select [ class "select", onInput SetEditOrgCurrency ]
                                            [ option [ value "USD", selected (model.editOrgCurrency == "USD") ] [ text "USD ($1 per 1,000 credits)" ]
                                            , option [ value "INR", selected (model.editOrgCurrency == "INR") ] [ text "INR (₹100 per 1,000 credits)" ]
                                            ]
                                        ]
                                    ]
                                , div [ class "form-actions" ]
                                    [ button [ type_ "button", class "btn btn-sm", onClick CancelEditOrg ] [ text "Cancel" ]
                                    , button [ type_ "submit", class "btn btn-sm btn-primary", disabled model.savingEditOrg ]
                                        [ text
                                            (if model.savingEditOrg then
                                                "Saving…"

                                             else
                                                "Save"
                                            )
                                        ]
                                    ]
                                ]
                            ]
                        ]
                    ]
                ]

            else
                []
           )


viewBillingCard : Model -> Html Msg
viewBillingCard model =
    div [ class "card" ]
        [ case model.billing of
            RemoteData.NotAsked ->
                text ""

            RemoteData.Loading ->
                Ui.loadingCard "Loading billing details…"

            RemoteData.Failure err ->
                Ui.errorCard (Api.httpErrorToString err)

            RemoteData.Success b ->
                div []
                    [ h2 [] [ text ("Prepaid Credits · " ++ b.name) ]
                    , p [ class "muted small" ]
                        [ text
                            (if b.billingExempt then
                                "This org is billing-exempt."

                             else
                                "Balance: " ++ String.fromInt b.creditsBalance ++ " credits · 1 credit = 1 delivered email · 1,000 credits = $1 USD / ₹100 INR. Credits never expire."
                            )
                        ]
                    , if not b.billingExempt then
                        form [ onSubmit (SubmitOrder b.orgId b.currency) ]
                            [ div [ class "form-grid" ]
                                [ div [ class "field" ]
                                    [ label [] [ text "Credit Pack" ]
                                    , select [ class "select", onInput SetOrderCredits ]
                                        [ option [ value "1000", selected (model.orderCredits == 1000) ] [ text (packLabel 1000 b.currency) ]
                                        , option [ value "5000", selected (model.orderCredits == 5000) ] [ text (packLabel 5000 b.currency) ]
                                        , option [ value "10000", selected (model.orderCredits == 10000) ] [ text (packLabel 10000 b.currency) ]
                                        , option [ value "25000", selected (model.orderCredits == 25000) ] [ text (packLabel 25000 b.currency) ]
                                        ]
                                    ]
                                ]
                            , div [ class "form-actions" ]
                                [ button [ type_ "submit", class "btn btn-primary", disabled model.ordering ]
                                    [ text
                                        (if model.ordering then
                                            "Creating Order…"

                                         else
                                            "Buy Credits"
                                        )
                                    ]
                                ]
                            ]

                      else
                        text ""
                    , if not (List.isEmpty b.payments) then
                        div [ Html.Attributes.style "margin-top" "16px" ]
                            [ h3 [] [ text "Recent Payments" ]
                            , div [ class "table-wrap" ]
                                [ table []
                                    [ thead []
                                        [ tr []
                                            [ th [] [ text "Date" ]
                                            , th [] [ text "Credits" ]
                                            , th [] [ text "Status" ]
                                            , th [] [ text "Payment ID" ]
                                            ]
                                        ]
                                    , tbody []
                                        (List.map
                                            (\p ->
                                                tr []
                                                    [ td [ class "mono small" ] [ text p.createdAt ]
                                                    , td [ class "mono" ] [ text (String.fromInt p.credits) ]
                                                    , td [] [ Ui.badge "badge-ok" p.status ]
                                                    , td [ class "mono small" ] [ text p.paymentId ]
                                                    ]
                                            )
                                            b.payments
                                        )
                                    ]
                                ]
                            ]

                      else
                        text ""
                    ]
        ]


packLabel : Int -> String -> String
packLabel credits currency =
    let
        packs =
            credits // 1000
    in
    if currency == "INR" then
        String.fromInt credits ++ " credits — ₹" ++ String.fromInt (packs * 100)

    else
        String.fromInt credits ++ " credits — $" ++ String.fromInt packs
